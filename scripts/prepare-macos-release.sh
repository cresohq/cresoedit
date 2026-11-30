#!/usr/bin/env bash
set -euo pipefail

if [[ "${1:-}" == "--help" ]]; then
    echo "Usage: $0"
    echo "Builds and signs a macOS release under dist/release/."
    echo "Uses the commit tagged for the app version, or the current clean checkout if untagged."
    echo "Uses the Sparkle key in the macOS Keychain (account: cresohq)."
    exit 0
fi

fail() {
    echo "ERROR: $*" >&2
    exit 1
}

[[ $# -eq 0 ]] || fail "Run $0 --help for usage."
[[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]] || fail "An Apple Silicon Mac is required."

root_dir="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root_dir"
release_repo="cresohq/cresoedit"
keychain_account="cresohq"
sparkle_dir="$root_dir/target/sparkle/Release"

export PATH="${HOME}/.cargo/bin:${PATH}"
for tool in cargo cargo-about ditto gh python3; do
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
        CRESO_RELEASE_TAG="$tag" \
        CRESO_SPARKLE_APP="$sparkle_dir/sparkle.app" \
        CRESO_SPARKLE_PUBLIC_KEY="$public_key" \
        CRESO_SPARKLE_FEED_URL="https://raw.githubusercontent.com/$release_repo/sparkle-feed/appcast.xml" \
        CRESO_ADDON_PUBLIC_KEY="$addon_key" \
        ./scripts/bundle-macos.sh
)

archive_name="CresoEdit-$tag-macOS-arm64.zip"
download_prefix="https://github.com/$release_repo/releases/download/$tag/"
ditto -c -k --sequesterRsrc --keepParent "$source_dir/dist/CresoEdit.app" "$release_dir/$archive_name"
"$sparkle_dir/generate_appcast" --account "$keychain_account" --maximum-deltas 0 \
    --download-url-prefix "$download_prefix" -o "$release_dir/appcast.xml" "$release_dir"

grep -Fq "url=\"${download_prefix}${archive_name}\"" "$release_dir/appcast.xml" &&
    grep -Fq 'sparkle:edSignature=' "$release_dir/appcast.xml" &&
    grep -Fq '<!-- sparkle-signatures:' "$release_dir/appcast.xml" ||
    fail "Expected a signed appcast pointing to the release archive."

if [[ "$source_dir" == "$root_dir" ]]; then
    git_status="$(git status --porcelain)"
    [[ "$(git rev-parse HEAD)" == "$source_commit" && -z "$git_status" ]] ||
        fail "The checkout changed during the build. Run again from the release commit."
fi

printf '%s\n' "$notes" > "$release_dir/notes.md"
printf '%s\n' "$source_commit" > "$release_dir/commit.txt"
printf '\nLocal release files for %s are ready in %s\n' "$tag" "$release_dir"
release_dir=""
