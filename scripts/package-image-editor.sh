#!/usr/bin/env bash
set -euo pipefail

repo_dir="$(cd "$(dirname "$0")/.." && pwd)"
output_dir="${1:-"$repo_dir/target/addons"}"
manifest="$repo_dir/extensions/image-editor/extension.toml"
target_dir="$(cargo metadata --locked --no-deps --format-version 1 --manifest-path "$repo_dir/Cargo.toml" | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')"

export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-13.0}"
cargo build --locked --release --manifest-path "$repo_dir/Cargo.toml" --package creso-image-editor
python3 "$repo_dir/scripts/package-addon.py" "$manifest" "$output_dir" --native "$target_dir/release/creso-image-editor"
