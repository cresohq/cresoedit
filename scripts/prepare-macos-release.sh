#!/usr/bin/env bash
set -euo pipefail

if [[ "${1:-}" == "--help" ]]; then
    echo "Usage: $0 [--local-only [--unsigned] | --draft-only RELEASE_DIR | --check-signing] [--skip-linux]"
    echo "Builds, Developer-ID signs, notarizes, staples, and Sparkle-signs a macOS release,"
    echo "then creates a GitHub draft from the pushed tag. The Linux Packages workflow runs on"
    echo "GitHub at the same time; its packages are attached to the draft."
    echo "  --local-only              Build, sign, and notarize without creating a draft."
    echo "  --unsigned                Ad-hoc sign and skip notarization (only with --local-only);"
    echo "                            also skips the check for unpublished extensions."
    echo "  --draft-only RELEASE_DIR  Create a draft from previously built release files."
    echo "  --check-signing           Verify Developer ID certificate and notarytool profile."
    echo "  --skip-linux              Do not build or attach the Linux packages."
    echo ""
    echo "Environment variables:"
    echo "  CRESO_CODESIGN_IDENTITY   Developer ID Application identity (auto-detected if unique)."
    echo "  CRESO_NOTARY_PROFILE      notarytool Keychain profile (default: cresoedit-notary)."
    echo "Uses the Sparkle key in the macOS Keychain (account: cresohq)."
    exit 0
fi

fail() {
    echo "ERROR: $*" >&2
    exit 1
}

root_dir="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=scripts/macos-signing.sh
source "$root_dir/scripts/macos-signing.sh"

mode=""
unsigned=0
skip_linux=0
draft_dir=""
while [[ $# -gt 0 ]]; do
    case "$1" in
        --skip-linux)
            skip_linux=1
            shift
            ;;
        --local-only)
            [[ -z "$mode" ]] || fail "Run $0 --help for usage."
            mode="--local-only"
            shift
            ;;
        --unsigned)
            unsigned=1
            shift
            ;;
        --draft-only)
            [[ -z "$mode" && $# -ge 2 ]] || fail "Provide the release directory after --draft-only."
            mode="--draft-only"
            draft_dir="$2"
            shift 2
            ;;
        --check-signing)
            [[ -z "$mode" && $# -eq 1 ]] || fail "Run $0 --help for usage."
            check_signing_setup "${CRESO_NOTARY_PROFILE:-}"
            exit 0
            ;;
        *)
            fail "Run $0 --help for usage."
            ;;
    esac
done

if [[ "$unsigned" -eq 1 && "$mode" != "--local-only" ]]; then
    fail "--unsigned is only allowed together with --local-only."
fi

release_repo="cresohq/cresoedit"
keychain_account="cresohq"
sparkle_dir="$root_dir/target/sparkle/Release"
notary_profile="${CRESO_NOTARY_PROFILE:-${CRESO_DEFAULT_NOTARY_PROFILE}}"

verify_remote_tag() {
    local tag="$1" source_commit="$2" refs remote_commit
    refs="$(git ls-remote --exit-code "https://github.com/$release_repo.git" "refs/tags/$tag" "refs/tags/$tag^{}")" ||
        fail "Could not read tag $tag on $release_repo. Push the release tag before creating a draft."
    remote_commit="$(awk 'NR == 1 { ref = $1 } /\^\{\}$/ { peeled = $1 } END { print (peeled ? peeled : ref) }' <<< "$refs")"
    [[ "$remote_commit" == "$source_commit" ]] || fail "GitHub tag $tag points to a different commit than the release files."
}

check_appcast() {
    local dir="$1" tag="$2" archive_name="CresoEdit-$2-macOS-arm64.zip"
    grep -Fq "url=\"https://github.com/$release_repo/releases/download/$tag/$archive_name\"" "$dir/appcast.xml" &&
        grep -Fq 'sparkle:edSignature=' "$dir/appcast.xml" &&
        grep -Fq '<!-- sparkle-signatures:' "$dir/appcast.xml" ||
        fail "Expected a signed appcast pointing to the release archive."
}

# The release notes open with `### Highlights` (after an optional note from the maintainer), so the
# GitHub release and the announcement lead with what users notice most.
check_highlights() {
    local version="$1" notes="$2"
    awk '
        /^### / && $0 != "### Note from the maintainer" { first = $0; exit }
        END { exit first != "### Highlights" }
    ' <<< "$notes" || fail "Open ## $version in CHANGELOG.md with a ### Highlights section (3-5 bullets) above the detailed entries."
    awk '
        $0 == "### Highlights" { inside = 1; next }
        inside && /^### / { exit }
        inside && /^- / { bullets++ }
        END { exit bullets == 0 }
    ' <<< "$notes" || fail "Add 3-5 bullets under ### Highlights in ## $version of CHANGELOG.md."
}

# Every first-party extension changed for this release must be published first: the new app may no
# longer run the older packages. Checks the release commit's ledger, so it also works for an older tag.
require_published_extensions() {
    local commit="$1" dir status=0
    dir="$(mktemp -d)"
    if git archive "$commit" extensions | tar -xf - -C "$dir"; then
        (cd "$dir" && python3 -I "$root_dir/scripts/extensions-to-release.py" --require-published) || status=$?
    else
        status=2
    fi
    rm -rf -- "$dir"
    [[ "$status" -ne 2 ]] || fail "Could not read the extensions of $commit."
    [[ "$status" -eq 0 ]] ||
        fail "Publish the extensions listed above, pull the commits that record them, and tag that commit."
}

linux_workflow="linux-packages.yml"
linux_run_id=""

# Prints the id of a Linux Packages run for this tag that succeeded or is still running. The workflow
# runs from main (so a fixed workflow also builds an existing tag) and checks out the tag itself.
# A run only counts when it started after the tagged commit was made: a tag that was moved to a new
# commit keeps its name, so an older run with the same title built different code.
find_linux_run() {
    local tag="$1" source_commit="$2" committed_at
    committed_at="$(git show -s --format=%ct "$source_commit")" ||
        fail "Could not read the commit time of $source_commit."
    gh run list --repo "$release_repo" --workflow "$linux_workflow" --limit 30 \
        --json databaseId,displayTitle,status,conclusion,createdAt \
        --jq "[.[] | select(.displayTitle == \"Linux Packages $tag\"
              and (.createdAt | fromdateiso8601) >= $committed_at
              and (.status != \"completed\" or .conclusion == \"success\"))][0].databaseId // empty"
}

# Starts the Linux Packages workflow for the tag (or reuses a matching run) and sets linux_run_id.
start_linux_packages() {
    local tag="$1" source_commit="$2"
    [[ "$skip_linux" -eq 0 ]] || return 0
    linux_run_id="$(find_linux_run "$tag" "$source_commit")"
    if [[ -n "$linux_run_id" ]]; then
        printf 'Reusing Linux Packages run %s for %s\n' "$linux_run_id" "$tag"
        return 0
    fi
    gh workflow run "$linux_workflow" --repo "$release_repo" --ref main -f "release_tag=$tag" ||
        fail "Could not start the Linux Packages workflow for $tag."
    for _ in $(seq 1 30); do
        sleep 4
        linux_run_id="$(find_linux_run "$tag" "$source_commit")"
        if [[ -n "$linux_run_id" ]]; then
            printf 'Linux Packages run %s builds %s on GitHub\n' "$linux_run_id" "$tag"
            return 0
        fi
    done
    fail "The Linux Packages run for $tag did not show up. Check the Actions tab, or pass --skip-linux."
}

# Writes NAME.sha256 next to a staged alias in the same format as `sha256sum` / package-linux.sh.
write_versionless_checksum() {
    local dest_dir="$1" alias_name="$2" hash
    if command -v sha256sum >/dev/null; then
        (cd "$dest_dir" && sha256sum -- "$alias_name" >"$alias_name.sha256") ||
            fail "Could not write checksum for $alias_name."
        return 0
    fi
    hash="$(shasum -a 256 "$dest_dir/$alias_name" | awk '{ print $1 }')" ||
        fail "Could not hash $alias_name."
    [[ -n "$hash" ]] || fail "Empty checksum for $alias_name."
    printf '%s  %s\n' "$hash" "$alias_name" >"$dest_dir/$alias_name.sha256" ||
        fail "Could not write checksum for $alias_name."
}

# Copies a package under a stable (versionless) name and writes a matching .sha256 next to it.
# The in-app updater keeps using the versioned names; these aliases feed
# https://github.com/.../releases/latest/download/<alias>.
stage_versionless_alias() {
    local package="$1" alias_name="$2" dest_dir="$3" alias_path checksum_path
    [[ -s "$package" ]] || fail "Missing package for alias $alias_name."
    alias_path="$dest_dir/$alias_name"
    cp -f -- "$package" "$alias_path"
    write_versionless_checksum "$dest_dir" "$alias_name"
    checksum_path="$alias_path.sha256"
    [[ -s "$alias_path" && -s "$checksum_path" ]] || fail "Alias staging failed for $alias_name."
    printf '%s\n' "$alias_path" "$checksum_path"
}

# Uploads the macOS ZIP again under CresoEdit-macOS-arm64.zip (no .sha256; Homebrew hashes the ZIP itself).
attach_macos_versionless_alias() {
    local dir="$1" tag="$2" zip_path alias_path
    zip_path="$dir/CresoEdit-$tag-macOS-arm64.zip"
    [[ -s "$zip_path" ]] || fail "Missing macOS archive $zip_path."
    alias_path="$dir/CresoEdit-macOS-arm64.zip"
    cp -f -- "$zip_path" "$alias_path"
    gh release upload "$tag" "$alias_path" --repo "$release_repo" --clobber ||
        fail "Could not attach the versionless macOS archive to $tag."
    printf 'Attached versionless macOS archive CresoEdit-macOS-arm64.zip to %s\n' "$tag"
}

# Waits for the Linux Packages run, checks the expected files, and attaches them to the draft.
attach_linux_packages() {
    local dir="$1" tag="$2" source_commit="$3" version="${2#v}" linux_dir name alias_dir
    [[ "$skip_linux" -eq 0 ]] || return 0
    [[ -n "$linux_run_id" ]] || start_linux_packages "$tag" "$source_commit"
    printf 'Waiting for Linux Packages run %s...\n' "$linux_run_id"
    gh run watch "$linux_run_id" --repo "$release_repo" --exit-status --interval 30 >/dev/null ||
        fail "Linux Packages run $linux_run_id failed. The draft has no Linux packages yet; rerun with --draft-only $dir."
    linux_dir="$dir/linux"
    rm -rf -- "$linux_dir"
    gh run download "$linux_run_id" --repo "$release_repo" --dir "$linux_dir" ||
        fail "Could not download the Linux packages of run $linux_run_id."
    local files=()
    for name in "CresoEdit-$version-x86_64.AppImage" "CresoEdit-$version-aarch64.AppImage" \
        "cresoedit_${version}_amd64.deb" "cresoedit_${version}_arm64.deb" \
        "cresoedit-$version-linux-x86_64.tar.gz" "cresoedit-$version-linux-aarch64.tar.gz"; do
        local package checksum
        package="$(find "$linux_dir" -type f -name "$name" -print -quit)"
        checksum="$(find "$linux_dir" -type f -name "$name.sha256" -print -quit)"
        [[ -s "$package" && -s "$checksum" ]] || fail "Run $linux_run_id did not produce $name and $name.sha256."
        files+=("$package" "$checksum")
    done
    alias_dir="$dir/versionless"
    rm -rf -- "$alias_dir"
    mkdir -p -- "$alias_dir"
    local versioned package alias_name staged
    for versioned in \
        "CresoEdit-$version-x86_64.AppImage:CresoEdit-x86_64.AppImage" \
        "CresoEdit-$version-aarch64.AppImage:CresoEdit-aarch64.AppImage" \
        "cresoedit_${version}_amd64.deb:cresoedit_amd64.deb" \
        "cresoedit_${version}_arm64.deb:cresoedit_arm64.deb" \
        "cresoedit-$version-linux-x86_64.tar.gz:cresoedit-linux-x86_64.tar.gz" \
        "cresoedit-$version-linux-aarch64.tar.gz:cresoedit-linux-aarch64.tar.gz"; do
        name="${versioned%%:*}"
        alias_name="${versioned#*:}"
        package="$(find "$linux_dir" -type f -name "$name" -print -quit)"
        # shellcheck disable=SC2207
        staged=($(stage_versionless_alias "$package" "$alias_name" "$alias_dir"))
        files+=("${staged[@]}")
    done
    gh release upload "$tag" "${files[@]}" --repo "$release_repo" --clobber ||
        fail "Could not attach the Linux packages to the $tag draft."
    printf 'Attached %s Linux files (including versionless aliases) to the %s draft\n' "${#files[@]}" "$tag"
}

create_draft() {
    local dir="$1" tag="$2" source_commit="$3" existing url
    verify_remote_tag "$tag" "$source_commit"
    existing="$(gh release view "$tag" --repo "$release_repo" --json isDraft,url \
        --jq 'if .isDraft then "draft " + .url else "published " + .url end' 2>/dev/null)" || existing=""
    case "$existing" in
        draft\ *)
            attach_macos_versionless_alias "$dir" "$tag"
            attach_linux_packages "$dir" "$tag" "$source_commit"
            printf 'Existing GitHub draft, review its attachments: %s\n' "${existing#draft }"
            return 0
            ;;
        published\ *) fail "Release $tag is already published at ${existing#published }." ;;
    esac

    if ! url="$(gh release create "$tag" "$dir/CresoEdit-$tag-macOS-arm64.zip" "$dir/appcast.xml" \
        --repo "$release_repo" --verify-tag --draft --title "CresoEdit $tag" --notes-file "$dir/notes.md")"; then
        url="$(gh release view "$tag" --repo "$release_repo" --json isDraft,url \
            --jq 'select(.isDraft) | .url' 2>/dev/null)" || url=""
        if [[ -n "$url" ]]; then
            echo "Inspect the existing draft and its attachments at $url" >&2
        fi
        fail "Draft creation did not complete. Release files are available at $dir."
    fi
    attach_macos_versionless_alias "$dir" "$tag"
    attach_linux_packages "$dir" "$tag" "$source_commit"
    printf 'GitHub release draft: %s\n' "$url"
}

if [[ "$mode" == --draft-only ]]; then
    command -v gh >/dev/null || fail "GitHub CLI (gh) is required."
    artifact_dir="$(cd "$draft_dir" && pwd)" || fail "Could not open release directory $draft_dir."
    archives=("$artifact_dir"/CresoEdit-v*-macOS-arm64.zip)
    [[ ${#archives[@]} -eq 1 && -s "${archives[0]}" && -s "$artifact_dir/notes.md" &&
        -s "$artifact_dir/commit.txt" ]] || fail "Expected one release ZIP, notes.md, and commit.txt in $artifact_dir."
    archive_name="${archives[0]##*/}"
    tag="${archive_name#CresoEdit-}"
    tag="${tag%-macOS-arm64.zip}"
    [[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Expected a versioned release archive name."
    check_appcast "$artifact_dir" "$tag"
    create_draft "$artifact_dir" "$tag" "$(< "$artifact_dir/commit.txt")"
    exit 0
fi

[[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]] || fail "An Apple Silicon Mac is required."
cd "$root_dir"
export PATH="${HOME}/.cargo/bin:${PATH}"
for tool in cargo cargo-about codesign ditto gh python3 security spctl xcrun; do
    command -v "$tool" >/dev/null || fail "Missing $tool. See the macOS release setup in README.md."
done

checkout_commit="$(git rev-parse HEAD)"
git_status="$(git status --porcelain)"
[[ -z "$git_status" ]] || fail "Commit your release changes before building."

package_info="$(cargo metadata --locked --no-deps --format-version 1 | python3 -c '
import json
import sys

metadata = json.load(sys.stdin)
print(next(package["version"] for package in metadata["packages"] if package["name"] == "creso-app"))
print(metadata["target_directory"])
')"
version="${package_info%%$'\n'*}"
target_dir="${package_info#*$'\n'}"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Expected a three-part app version, got $version."
tag="v$version"
source_commit="$checkout_commit"
if tag_commit="$(git rev-parse --verify --quiet "refs/tags/$tag^{commit}")"; then
    source_commit="$tag_commit"
fi
changelog="$(git show "$source_commit:CHANGELOG.md")"
notes="$(awk -v version="$version" '
    $0 == "## " version { found = 1; next }
    found && /^## / { exit }
    found { if (NF) has_notes = 1; print }
    END { if (!has_notes) exit 1 }
' <<< "$changelog")" || fail "Add release notes under ## $version in CHANGELOG.md."
check_highlights "$version" "$notes"
if [[ "$unsigned" -eq 0 ]]; then
    require_published_extensions "$source_commit"
fi

if [[ "$mode" != --local-only ]]; then
    verify_remote_tag "$tag" "$source_commit"
    # The Linux packages build on GitHub while this Mac builds and notarizes.
    start_linux_packages "$tag" "$source_commit"
fi

codesign_identity="-"
if [[ "$unsigned" -eq 0 ]]; then
    codesign_identity="$(resolve_codesign_identity "${CRESO_CODESIGN_IDENTITY:-}")" ||
        fail "Could not resolve a Developer ID Application certificate. Run './scripts/macos-signing.sh check' for details."
    [[ "$codesign_identity" != "-" ]] ||
        fail "Refusing to release with ad-hoc signing. Pass '--local-only --unsigned' for unsigned local testing."
    check_notary_profile "$notary_profile" ||
        fail "Notary profile '${notary_profile}' is not ready. Run './scripts/macos-signing.sh check' for details."
fi

release_root="$root_dir/dist/release"
mkdir -p "$release_root"
build_lock="$release_root/.local-build"
mkdir "$build_lock" || fail "Another local release build is using $build_lock."
release_dir=""
snapshot_dir=""
cleanup() {
    if [[ -n "$release_dir" ]]; then
        rm -rf -- "$release_dir"
    fi
    if [[ -n "$snapshot_dir" ]]; then
        rm -rf -- "$snapshot_dir"
    fi
    rmdir "$build_lock"
}
trap cleanup EXIT

if [[ ! -x "$sparkle_dir/generate_keys" || ! -x "$sparkle_dir/generate_appcast" ||
      ! -x "$sparkle_dir/sparkle.app/Contents/MacOS/sparkle" || ! -s "$sparkle_dir/Sparkle-LICENSE.txt" ]]; then
    ./scripts/build-sparkle.sh
fi

public_key="$(gh variable get SPARKLE_PUBLIC_KEY --repo "$release_repo")"
addon_key="$(gh variable get CRESO_ADDON_PUBLIC_KEY --repo "$release_repo")"
[[ -n "$public_key" && -n "$addon_key" ]] || fail "Missing a repository verification key."
keychain_public_key="$("$sparkle_dir/generate_keys" --account "$keychain_account" -p)" ||
    fail "Could not read the existing Sparkle key for account $keychain_account."
[[ "$keychain_public_key" == "$public_key" ]] || fail "The Keychain Sparkle key does not match the repository public key."

source_dir="$root_dir"
if [[ "$source_commit" != "$checkout_commit" ]]; then
    snapshot_dir="$(mktemp -d "$release_root/.source.XXXXXX")"
    git archive "$source_commit" | tar -xf - -C "$snapshot_dir"
    source_dir="$snapshot_dir"
fi

release_dir="$(mktemp -d "$release_root/$tag.XXXXXX")"
printf 'Building %s from %s\n' "$tag" "$source_commit"

(
    cd "$source_dir"
    CARGO_TARGET_DIR="$target_dir" \
        CRESO_CODESIGN_IDENTITY="$codesign_identity" \
        CRESO_RELEASE_TAG="$tag" \
        CRESO_SPARKLE_APP="$sparkle_dir/sparkle.app" \
        CRESO_SPARKLE_PUBLIC_KEY="$public_key" \
        CRESO_SPARKLE_FEED_URL="https://raw.githubusercontent.com/$release_repo/sparkle-feed/appcast.xml" \
        CRESO_ADDON_PUBLIC_KEY="$addon_key" \
        ./scripts/bundle-macos.sh
)

if [[ "$unsigned" -eq 0 ]]; then
    verify_app_signature "$source_dir/dist/CresoEdit.app" "$codesign_identity"
    notarize_and_staple_app "$source_dir/dist/CresoEdit.app" "$notary_profile"
fi

archive_name="CresoEdit-$tag-macOS-arm64.zip"
download_prefix="https://github.com/$release_repo/releases/download/$tag/"
ditto -c -k --sequesterRsrc --keepParent "$source_dir/dist/CresoEdit.app" "$release_dir/$archive_name"
"$sparkle_dir/generate_appcast" --account "$keychain_account" --maximum-deltas 0 \
    --download-url-prefix "$download_prefix" -o "$release_dir/appcast.xml" "$release_dir"

check_appcast "$release_dir" "$tag"

if [[ "$source_dir" == "$root_dir" ]]; then
    git_status="$(git status --porcelain)"
    [[ "$(git rev-parse HEAD)" == "$source_commit" && -z "$git_status" ]] ||
        fail "The checkout changed during the build. Run again from the release commit."
fi

printf '%s\n' "$notes" > "$release_dir/notes.md"
printf '%s\n' "$source_commit" > "$release_dir/commit.txt"
printf '\nLocal release files for %s are ready in %s\n' "$tag" "$release_dir"
artifact_dir="$release_dir"
release_dir=""
if [[ "$mode" != --local-only ]]; then
    create_draft "$artifact_dir" "$tag" "$source_commit"
fi
