#!/usr/bin/env bash
# Signs the program inside a native extension package for the macOS app bundle, in place.
#
# Usage: scripts/sign-bundled-addon.sh <package.zip> <identity> <identifier>
set -euo pipefail
scripts="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=scripts/modern-python.sh
. "$scripts/modern-python.sh"
# shellcheck source=scripts/macos-signing.sh
. "$scripts/macos-signing.sh"

package="$1"
work="$(mktemp -d "${TMPDIR:-/tmp}/creso-bundled-addon.XXXXXX")"
trap 'rm -rf -- "$work"' EXIT
unzip -q "$package" extension.toml plugin -d "$work"
chmod +x "$work/plugin"
sign_macho_binary "$work/plugin" "$2" "$3"
signed="$(python3 -I "$scripts/package-addon.py" "$work/extension.toml" "$work/out" --native "$work/plugin")"
mv "$signed" "$package"
