#!/usr/bin/env bash
# Builds the GitHub Stars extension ZIP (manifest only: the status bar badge is built into CresoEdit).
set -euo pipefail

repo_dir="$(cd "$(dirname "$0")/.." && pwd)"
output_dir="${1:-"$repo_dir/target/addons"}"

python3 "$repo_dir/scripts/package-addon.py" "$repo_dir/extensions/github-stars/extension.toml" "$output_dir"
