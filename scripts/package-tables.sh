#!/usr/bin/env bash
# Builds the Creso Tables extension ZIP (manifest only: the table view is built into CresoEdit).
set -euo pipefail

repo_dir="$(cd "$(dirname "$0")/.." && pwd)"
output_dir="${1:-"$repo_dir/target/addons"}"

python3 "$repo_dir/scripts/package-addon.py" "$repo_dir/extensions/tables/extension.toml" "$output_dir"
