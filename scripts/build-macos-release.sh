#!/usr/bin/env bash
set -euo pipefail
# shellcheck source=scripts/modern-python.sh
. "$(dirname "${BASH_SOURCE[0]}")/modern-python.sh"

if [[ "${1:-}" == "--help" ]]; then
    echo "Usage: $0 [--out DIR] [--unsigned] | --check-signing"
    echo "Builds, Developer-ID signs, notarizes, staples, and Sparkle-signs the macOS release of the"
    echo "checked-out version. Writes CresoEdit-vX.Y.Z-macOS-arm64.zip, appcast.xml, and notes.md."
    echo "The App Release workflow runs it on the creso-mac runner and uploads the files to the draft;"
    echo "run it yourself only to test a release build."
    echo "  --out DIR        Write the release files into DIR (new or empty). Default: a new folder"
    echo "                   under dist/release/."
    echo "  --unsigned       Ad-hoc sign and skip notarization; also skips the check for"
    echo "                   unpublished extensions."
    echo "  --check-signing  Verify Developer ID certificate and notarytool profile."
    echo ""
    echo "Environment variables:"
    echo "  CRESO_CODESIGN_IDENTITY   Developer ID Application identity (auto-detected if unique)."
    echo "  CRESO_NOTARY_PROFILE      notarytool Keychain profile (default: cresoedit-notary)."
    echo "  CRESO_SPARKLE_PUBLIC_KEY  Sparkle public key (default: the repository variable)."
    echo "  CRESO_ADDON_PUBLIC_KEY    Extension catalog public key (default: the repository variable)."
    echo "  CRESO_SPARKLE_DIR         Folder for the Sparkle tools (default: target/sparkle)."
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

unsigned=0
out_dir=""
while [[ $# -gt 0 ]]; do
    case "$1" in
        --unsigned)
            unsigned=1
            shift
            ;;
        --out)
            [[ $# -ge 2 && -n "$2" ]] || fail "Provide a folder after --out."
            out_dir="$2"
            shift 2
            ;;
        --check-signing)
            [[ $# -eq 1 ]] || fail "Run $0 --help for usage."
            check_signing_setup "${CRESO_NOTARY_PROFILE:-}"
            exit 0
            ;;
        *)
            fail "Run $0 --help for usage."
            ;;
    esac
done

release_repo="cresohq/cresoedit"
keychain_account="cresohq"
sparkle_dir="${CRESO_SPARKLE_DIR:-$root_dir/target/sparkle}/Release"
notary_profile="${CRESO_NOTARY_PROFILE:-${CRESO_DEFAULT_NOTARY_PROFILE}}"

check_appcast() {
    local dir="$1" tag="$2" archive_name="CresoEdit-$2-macOS-arm64.zip"
    grep -Fq "url=\"https://github.com/$release_repo/releases/download/$tag/$archive_name\"" "$dir/appcast.xml" &&
        grep -Fq 'sparkle:edSignature=' "$dir/appcast.xml" &&
        grep -Fq '<!-- sparkle-signatures:' "$dir/appcast.xml" ||
        fail "Expected a signed appcast pointing to the release archive."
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

# Reads a repository variable unless the environment already provides it.
repository_key() {
    local value="$1" name="$2"
    if [[ -z "$value" ]]; then
        value="$(gh variable get "$name" --repo "$release_repo")" || fail "Could not read the $name variable."
    fi
    [[ -n "$value" ]] || fail "Missing the $name repository variable."
    printf '%s\n' "$value"
}

[[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]] || fail "An Apple Silicon Mac is required."
cd "$root_dir"
export PATH="${HOME}/.cargo/bin:${PATH}"
for tool in cargo cargo-about codesign ditto python3 security spctl xcrun; do
    command -v "$tool" >/dev/null || fail "Missing $tool. See the macOS release setup in docs/releasing.md."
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
changelog_file="$(mktemp)"
git show "$source_commit:CHANGELOG.md" > "$changelog_file" || fail "Could not read CHANGELOG.md of $source_commit."
notes_status=0
notes="$("$root_dir/scripts/release-notes.sh" "$version" "$changelog_file")" || notes_status=$?
rm -f -- "$changelog_file"
[[ "$notes_status" -eq 0 ]] || exit "$notes_status"
if [[ "$unsigned" -eq 0 ]]; then
    require_published_extensions "$source_commit"
fi

codesign_identity="-"
if [[ "$unsigned" -eq 0 ]]; then
    codesign_identity="$(resolve_codesign_identity "${CRESO_CODESIGN_IDENTITY:-}")" ||
        fail "Could not resolve a Developer ID Application certificate. Run './scripts/macos-signing.sh check' for details."
    [[ "$codesign_identity" != "-" ]] ||
        fail "Refusing to release with ad-hoc signing. Pass '--unsigned' for unsigned local testing."
    check_notary_profile "$notary_profile" ||
        fail "Notary profile '${notary_profile}' is not ready. Run './scripts/macos-signing.sh check' for details."
fi

work_root="$target_dir/macos-release"
mkdir -p "$work_root"
build_lock="$work_root/.lock"
mkdir "$build_lock" || fail "Another release build is using $build_lock."
created_out=""
work_dir=""
snapshot_dir=""
cleanup() {
    if [[ -n "$created_out" ]]; then
        rm -rf -- "$created_out"
    fi
    if [[ -n "$work_dir" ]]; then
        rm -rf -- "$work_dir"
    fi
    if [[ -n "$snapshot_dir" ]]; then
        rm -rf -- "$snapshot_dir"
    fi
    rmdir "$build_lock"
}
trap cleanup EXIT

if [[ -n "$out_dir" ]]; then
    if [[ -e "$out_dir" ]]; then
        [[ -d "$out_dir" && -z "$(ls -A "$out_dir")" ]] || fail "$out_dir must be a new or empty folder."
    else
        mkdir -p "$out_dir"
        created_out="$out_dir"
    fi
    release_dir="$(cd "$out_dir" && pwd)"
else
    mkdir -p "$root_dir/dist/release"
    release_dir="$(mktemp -d "$root_dir/dist/release/$tag.XXXXXX")"
    created_out="$release_dir"
fi

if [[ ! -x "$sparkle_dir/generate_keys" || ! -x "$sparkle_dir/generate_appcast" ||
      ! -x "$sparkle_dir/sparkle.app/Contents/MacOS/sparkle" || ! -s "$sparkle_dir/Sparkle-LICENSE.txt" ]]; then
    ./scripts/build-sparkle.sh
fi

public_key="$(repository_key "${CRESO_SPARKLE_PUBLIC_KEY:-}" SPARKLE_PUBLIC_KEY)"
addon_key="$(repository_key "${CRESO_ADDON_PUBLIC_KEY:-}" CRESO_ADDON_PUBLIC_KEY)"
keychain_public_key="$("$sparkle_dir/generate_keys" --account "$keychain_account" -p)" ||
    fail "Could not read the existing Sparkle key for account $keychain_account."
[[ "$keychain_public_key" == "$public_key" ]] || fail "The Keychain Sparkle key does not match the repository public key."

source_dir="$root_dir"
if [[ "$source_commit" != "$checkout_commit" ]]; then
    snapshot_dir="$(mktemp -d "$work_root/source.XXXXXX")"
    git archive "$source_commit" | tar -xf - -C "$snapshot_dir"
    source_dir="$snapshot_dir"
fi

# The app bundle is built outside the release folder: generate_appcast reads every archive there.
work_dir="$(mktemp -d "$work_root/bundle.XXXXXX")"
app_bundle="$work_dir/CresoEdit.app"
printf 'Building %s from %s\n' "$tag" "$source_commit"

(
    cd "$source_dir"
    CARGO_TARGET_DIR="$target_dir" \
        CRESO_BUNDLE_DIR="$app_bundle" \
        CRESO_CODESIGN_IDENTITY="$codesign_identity" \
        CRESO_RELEASE_TAG="$tag" \
        CRESO_SPARKLE_APP="$sparkle_dir/sparkle.app" \
        CRESO_SPARKLE_PUBLIC_KEY="$public_key" \
        CRESO_SPARKLE_FEED_URL="https://raw.githubusercontent.com/$release_repo/sparkle-feed/appcast.xml" \
        CRESO_ADDON_PUBLIC_KEY="$addon_key" \
        ./scripts/bundle-macos.sh
)

if [[ "$unsigned" -eq 0 ]]; then
    verify_app_signature "$app_bundle" "$codesign_identity"
    notarize_and_staple_app "$app_bundle" "$notary_profile"
fi

archive_name="CresoEdit-$tag-macOS-arm64.zip"
download_prefix="https://github.com/$release_repo/releases/download/$tag/"
ditto -c -k --sequesterRsrc --keepParent "$app_bundle" "$release_dir/$archive_name"
"$sparkle_dir/generate_appcast" --account "$keychain_account" --maximum-deltas 0 \
    --download-url-prefix "$download_prefix" -o "$release_dir/appcast.xml" "$release_dir"

check_appcast "$release_dir" "$tag"

if [[ "$source_dir" == "$root_dir" ]]; then
    git_status="$(git status --porcelain)"
    [[ "$(git rev-parse HEAD)" == "$source_commit" && -z "$git_status" ]] ||
        fail "The checkout changed during the build. Run again from the release commit."
fi

printf '%s\n' "$notes" > "$release_dir/notes.md"
created_out=""
printf '\nRelease files for %s are ready in %s\n' "$tag" "$release_dir"
