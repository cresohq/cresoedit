#!/usr/bin/env bash
# Builds a submitted extension from a checkout of its pinned commit and packages it for this
# machine (`<id>-<version>-<platform>.zip` and its catalog entry), like the template's release
# workflow does. Used by the submission check and the publish workflow; run it only where no
# secret is available, because it runs the extension's build code.
#
# Usage: scripts/build-community-extension.sh <checkout> <package-path> <output-dir>
set -euo pipefail
# shellcheck source=scripts/modern-python.sh
. "$(dirname "${BASH_SOURCE[0]}")/modern-python.sh"
# shellcheck source=scripts/windows-python.sh
. "$(dirname "${BASH_SOURCE[0]}")/windows-python.sh"
# shellcheck source=scripts/windows-static-crt.sh
. "$(dirname "${BASH_SOURCE[0]}")/windows-static-crt.sh"

if [ "$#" -ne 3 ]; then
    echo "usage: $0 <checkout> <package-path> <output-dir>" >&2
    exit 2
fi
checkout="$(cd "$1" && pwd)"
folder="$(cd "$checkout/$2" && pwd)"
output="$3"
scripts="$(cd "$(dirname "$0")" && pwd)"
# Color themes are data: package the listed files without building anything.
if grep -Eq '^kind[[:space:]]*=[[:space:]]*"theme"' "$folder/extension.toml"; then
    python3 -I "$scripts/package-addon.py" "$folder/extension.toml" "$output"
    exit 0
fi
binary="$(python3 -I "$scripts/extension-submission.py" binary "$folder" | tr -d '\r')"
case "$OSTYPE" in msys* | cygwin*) binary="$binary.exe" ;; esac
target="${CARGO_TARGET_DIR:-${RUNNER_TEMP:-${TMPDIR:-/tmp}}/community-extension-target}"

# A rust-toolchain file in the package folder or above it picks the compiler.
dir="$folder"
while :; do
    if [ -f "$dir/rust-toolchain.toml" ] || [ -f "$dir/rust-toolchain" ]; then
        (cd "$dir" && rustup toolchain install --no-self-update)
        break
    fi
    [ "$dir" = "$checkout" ] && break
    dir="$(dirname "$dir")"
done

# The oldest macOS that CresoEdit itself runs on.
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-13.0}"
(cd "$folder" && cargo build --release --locked --target-dir "$target")
archive="$(python3 -I "$scripts/package-addon.py" "$folder/extension.toml" "$output" \
    --native "$target/release/$binary" | tr -d '\r')"
echo "$archive"
# Notices of libraries inside the program are published next to the package.
if [ -f "$folder/THIRD_PARTY_NOTICES.txt" ]; then
    cp "$folder/THIRD_PARTY_NOTICES.txt" "${archive%.zip}-NOTICES.txt"
fi
