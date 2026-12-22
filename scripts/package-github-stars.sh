#!/usr/bin/env bash
set -euo pipefail
# shellcheck source=scripts/modern-python.sh
. "$(dirname "${BASH_SOURCE[0]}")/modern-python.sh"

repo_dir="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=scripts/windows-python.sh
. "$repo_dir/scripts/windows-python.sh"
# shellcheck source=scripts/windows-static-crt.sh
. "$repo_dir/scripts/windows-static-crt.sh"
output_dir="${1:-"$repo_dir/target/addons"}"
manifest="$repo_dir/extensions/github-stars/extension.toml"
target_dir="$(cargo metadata --locked --no-deps --format-version 1 --manifest-path "$repo_dir/Cargo.toml" | python3 -c 'import json, sys; sys.stdout.write(json.load(sys.stdin)["target_directory"])')"

export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-13.0}"
cargo build --locked --release --manifest-path "$repo_dir/Cargo.toml" --package creso-github-stars

native_bin="$target_dir/release/creso-github-stars"
case "$OSTYPE" in msys* | cygwin*) native_bin="$native_bin.exe" ;; esac
signed_tmp=""
cleanup() {
    if [[ -n "$signed_tmp" ]]; then
        rm -f -- "$signed_tmp"
    fi
}
trap cleanup EXIT

if [[ -n "${CRESO_CODESIGN_IDENTITY:-}" && "${CRESO_CODESIGN_IDENTITY}" != "-" ]]; then
    # shellcheck source=scripts/macos-signing.sh
    source "$repo_dir/scripts/macos-signing.sh"
    signed_tmp="$(mktemp "${TMPDIR:-/tmp}/creso-github-stars-signed.XXXXXX")"
    cp "$native_bin" "$signed_tmp"
    chmod +x "$signed_tmp"
    sign_macho_binary "$signed_tmp" "$CRESO_CODESIGN_IDENTITY" "dev.cresoedit.addon.github-stars"
    native_bin="$signed_tmp"
fi

python3 "$repo_dir/scripts/package-addon.py" "$manifest" "$output_dir" --native "$native_bin"
