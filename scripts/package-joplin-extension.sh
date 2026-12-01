#!/usr/bin/env bash
set -euo pipefail

repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
target_dir="$(cargo metadata --locked --no-deps --format-version 1 --manifest-path "$repo_dir/Cargo.toml" | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')"
package_dir="$target_dir/extensions/creso.joplin"

cd -- "$repo_dir"
cargo build --locked --release --package creso-joplin --target-dir "$target_dir"

native_bin="$target_dir/release/creso-joplin"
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
    signed_tmp="$(mktemp "${TMPDIR:-/tmp}/creso-joplin-signed.XXXXXX")"
    cp "$native_bin" "$signed_tmp"
    chmod +x "$signed_tmp"
    sign_macho_binary "$signed_tmp" "$CRESO_CODESIGN_IDENTITY" "dev.cresoedit.addon.joplin"
    native_bin="$signed_tmp"
fi

if [[ $# -gt 0 ]]; then
    python3 "$repo_dir/scripts/package-addon.py" "$repo_dir/extensions/joplin/store.toml" "$1" \
        --native "$native_bin"
    exit
fi

mkdir -p -- "$package_dir"
install -m 644 "$repo_dir/extensions/joplin/extension.toml" "$package_dir/extension.toml"
install -m 755 "$native_bin" "$package_dir/creso-joplin"
printf 'Joplin extension package: %s\n' "$package_dir"
