#!/usr/bin/env bash
# Builds CresoEdit from this checkout and replaces the installed /Applications/CresoEdit.app.
#
# The build is signed with the Developer ID certificate from the Keychain, like a release. macOS ties
# permissions (microphone, files, ...) to the signature: an ad-hoc build with the same bundle ID
# takes them over, and the installed app has to ask again. The updater of the installed app is kept.
#
# This is for the maintainer's own Mac; without the certificate use ./scripts/bundle-macos.sh.
# CRESO_INSTALL_APP installs to another path.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=scripts/macos-signing.sh
source "${ROOT_DIR}/scripts/macos-signing.sh"

APP="${CRESO_INSTALL_APP:-/Applications/CresoEdit.app}"

identity="$(resolve_codesign_identity "${CRESO_CODESIGN_IDENTITY:-}")"
if [[ "$identity" == "-" ]]; then
    echo "Refusing to install an ad-hoc signed build: macOS would ask for every permission again." >&2
    exit 1
fi

mkdir -p "${ROOT_DIR}/target"
work_dir="$(mktemp -d "${ROOT_DIR}/target/install-macos.XXXXXX")"
staged="$(dirname "$APP")/.$(basename "$APP").new.$$"
previous="$(dirname "$APP")/.$(basename "$APP").previous.$$"
cleanup() {
    # Put the old app back when the swap stopped halfway.
    if [[ -d "$previous" && ! -e "$APP" ]]; then
        mv "$previous" "$APP"
    fi
    rm -rf -- "$work_dir" "$staged" "$previous"
}
trap cleanup EXIT

updater="${APP}/Contents/Helpers/sparkle.app"
if [[ -d "$updater" ]]; then
    ditto "$updater" "${work_dir}/sparkle.app"
    cp "${APP}/Contents/Resources/Third-Party-Notices/Sparkle.txt" "${work_dir}/Sparkle-LICENSE.txt"
    CRESO_SPARKLE_APP="${work_dir}/sparkle.app"
    CRESO_SPARKLE_PUBLIC_KEY="$(plutil -extract SUPublicEDKey raw "${APP}/Contents/Info.plist")"
    CRESO_SPARKLE_FEED_URL="$(plutil -extract SUFeedURL raw "${APP}/Contents/Info.plist")"
    export CRESO_SPARKLE_APP CRESO_SPARKLE_PUBLIC_KEY CRESO_SPARKLE_FEED_URL
else
    echo "==> ${APP} has no updater, so the new build has none either."
fi

CRESO_BUNDLE_DIR="${work_dir}/CresoEdit.app" CRESO_CODESIGN_IDENTITY="$identity" \
    "${ROOT_DIR}/scripts/bundle-macos.sh"

# Copy first, then swap by renaming, so a failed build or copy leaves the installed app alone.
ditto "${work_dir}/CresoEdit.app" "$staged"
if [[ -e "$APP" ]]; then
    mv "$APP" "$previous"
fi
mv "$staged" "$APP"

echo "==> Updated ${APP}"
echo "    Restart CresoEdit to use the new build."
