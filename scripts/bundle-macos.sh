#!/usr/bin/env bash
set -euo pipefail

if [ -d "${HOME}/.cargo/bin" ]; then
    export PATH="${HOME}/.cargo/bin:${PATH}"
fi

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=scripts/macos-signing.sh
source "${ROOT_DIR}/scripts/macos-signing.sh"

APP_NAME="CresoEdit"
BIN_NAME="cresoedit"
ICON_NAME="CresoEdit.icns"
# Agents bundle into a throwaway directory (AGENTS.md §6.1) so they never replace the
# user's `dist/CresoEdit.app`.
BUNDLE_DIR="${CRESO_BUNDLE_DIR:-${ROOT_DIR}/dist/${APP_NAME}.app}"
CONTENTS_DIR="${BUNDLE_DIR}/Contents"
MACOS_DIR="${CONTENTS_DIR}/MacOS"
RESOURCES_DIR="${CONTENTS_DIR}/Resources"
NOTICES_DIR="${RESOURCES_DIR}/Third-Party-Notices"
ENTITLEMENTS_PLIST="${ROOT_DIR}/crates/creso-app/assets/entitlements.plist"
SPARKLE_INFO=""

CODESIGN_IDENTITY="-"
if [[ -n "${CRESO_CODESIGN_IDENTITY:-}" && "${CRESO_CODESIGN_IDENTITY}" != "-" ]]; then
    CODESIGN_IDENTITY="$(resolve_codesign_identity "${CRESO_CODESIGN_IDENTITY}")"
    export CRESO_CODESIGN_IDENTITY="${CODESIGN_IDENTITY}"
fi

if [[ -n "${CRESO_SPARKLE_APP:-}${CRESO_SPARKLE_PUBLIC_KEY:-}${CRESO_SPARKLE_FEED_URL:-}" ]]; then
    : "${CRESO_SPARKLE_APP:?Path to the built Sparkle CLI app is required}"
    : "${CRESO_SPARKLE_PUBLIC_KEY:?Sparkle public key is required}"
    : "${CRESO_SPARKLE_FEED_URL:?Sparkle feed URL is required}"
    SPARKLE_LICENSE="$(dirname "${CRESO_SPARKLE_APP}")/Sparkle-LICENSE.txt"
    if [[ ! -x "${CRESO_SPARKLE_APP}/Contents/MacOS/sparkle" ]] ||
        [[ ! -s "${SPARKLE_LICENSE}" ]] ||
        [[ ! "${CRESO_SPARKLE_PUBLIC_KEY}" =~ ^[A-Za-z0-9+/]{43}=$ ]] ||
        [[ ! "${CRESO_SPARKLE_FEED_URL}" =~ ^https://[A-Za-z0-9./_:%-]+$ ]]; then
        echo "Expected the Sparkle CLI app and license from build-sparkle.sh, a valid public key, and an HTTPS feed URL." >&2
        exit 1
    fi
    SPARKLE_INFO="$(cat <<EOF
    <key>SUFeedURL</key>
    <string>${CRESO_SPARKLE_FEED_URL}</string>
    <key>SUPublicEDKey</key>
    <string>${CRESO_SPARKLE_PUBLIC_KEY}</string>
    <key>SUVerifyUpdateBeforeExtraction</key>
    <true/>
    <key>SURequireSignedFeed</key>
    <true/>
    <key>SUEnableAutomaticChecks</key>
    <false/>
EOF
)"
fi

package_info="$(cargo metadata --locked --no-deps --format-version 1 --manifest-path "${ROOT_DIR}/Cargo.toml" | python3 -c '
import json, sys
metadata = json.load(sys.stdin)
print(next(package["version"] for package in metadata["packages"] if package["name"] == "creso-app"))
print(metadata["target_directory"])
')"
APP_VERSION="${package_info%%$'\n'*}"
CARGO_TARGET_DIR="${package_info#*$'\n'}"
if [[ ! "${APP_VERSION}" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "Expected a three-part CresoEdit version, got ${APP_VERSION}." >&2
    exit 1
fi
if [[ -n "${CRESO_RELEASE_TAG:-}" && "${CRESO_RELEASE_TAG}" != "v${APP_VERSION}" ]]; then
    echo "Release tag ${CRESO_RELEASE_TAG} does not match Cargo version ${APP_VERSION}." >&2
    exit 1
fi

export MACOSX_DEPLOYMENT_TARGET=13.0

if ! command -v cargo-about >/dev/null 2>&1; then
    echo "Install cargo-about with: cargo install --locked --features cli cargo-about --version 0.9.3" >&2
    exit 1
fi

echo "==> Generating third-party notices..."
mkdir -p "${CARGO_TARGET_DIR}"
CARGO_NOTICES="${CARGO_TARGET_DIR}/third-party-notices.txt"
cargo about generate --locked --fail --workspace --manifest-path "${ROOT_DIR}/Cargo.toml" \
    --output-file "${CARGO_NOTICES}" "${ROOT_DIR}/licenses/dependencies.hbs"

echo "==> Building release binary (${BIN_NAME})..."
BUILD_MESSAGES="${CARGO_TARGET_DIR}/macos-build-messages.json"
cargo build --locked --release --manifest-path "${ROOT_DIR}/Cargo.toml" --bin "${BIN_NAME}" \
    --message-format=json-render-diagnostics >"${BUILD_MESSAGES}"
# Piper voices need espeak-ng's data at run time, and whisper-rs-sys must not bake build-host
# CPU extensions (GGML_NATIVE=ON) into the distributed binary.
BUILD_PATHS="$(python3 - "${BUILD_MESSAGES}" <<'PY'
import json, sys

data = whisper_out = ""
with open(sys.argv[1], encoding="utf-8") as messages:
    for line in messages:
        try:
            message = json.loads(line)
        except ValueError:
            continue
        if message.get("reason") == "build-script-executed":
            pkg = message["package_id"]
            if "espeak-rs-sys" in pkg:
                data = message["out_dir"] + "/share/espeak-ng-data"
            elif "whisper-rs-sys" in pkg:
                whisper_out = message["out_dir"]
print(data)
print(whisper_out)
PY
)"
ESPEAK_DATA="$(printf '%s\n' "${BUILD_PATHS}" | sed -n '1p')"
WHISPER_OUT="$(printf '%s\n' "${BUILD_PATHS}" | sed -n '2p')"
if [[ ! -f "${ESPEAK_DATA}/phontab" ]]; then
    echo "No espeak-ng data at '${ESPEAK_DATA}' (Piper voices need it)." >&2
    exit 1
fi
WHISPER_CACHE="${WHISPER_OUT}/build/CMakeCache.txt"
if [[ ! -f "${WHISPER_CACHE}" ]] || ! grep -qx 'GGML_NATIVE:BOOL=OFF' "${WHISPER_CACHE}"; then
    echo "whisper-rs-sys must be built with GGML_NATIVE=OFF (portable CPU baseline); check .cargo/config.toml." >&2
    exit 1
fi

echo "==> Assembling macOS bundle at ${BUNDLE_DIR}..."
rm -rf "${BUNDLE_DIR}"
mkdir -p "${MACOS_DIR}" "${NOTICES_DIR}"

cp "${CARGO_TARGET_DIR}/release/${BIN_NAME}" "${MACOS_DIR}/${BIN_NAME}"
chmod +x "${MACOS_DIR}/${BIN_NAME}"
cp "${ROOT_DIR}/crates/creso-app/assets/${ICON_NAME}" "${RESOURCES_DIR}/${ICON_NAME}"
cp "${ROOT_DIR}/LICENSE" "${RESOURCES_DIR}/LICENSE.txt"
cp "${CARGO_NOTICES}" "${NOTICES_DIR}/Cargo.txt"
cp "${ROOT_DIR}/licenses/"*.txt "${NOTICES_DIR}/"
cp "${ROOT_DIR}/crates/creso-ui/assets/sidebar/LICENSE.txt" "${NOTICES_DIR}/Codicons.txt"
cp "${ROOT_DIR}/crates/creso-ui/assets/icon-packs/vscode-icons-mac/LICENSE.txt" "${NOTICES_DIR}/VS-Code-Icons.txt"
# espeak-rs looks for `espeak-ng-data` next to the executable. Contents/MacOS is for code
# only (codesign treats what is there as nested code), so the data lives in Resources and
# a relative link next to the binary points at it.
ditto "${ESPEAK_DATA}" "${RESOURCES_DIR}/espeak-ng-data"
ln -s "../Resources/espeak-ng-data" "${MACOS_DIR}/espeak-ng-data"

# Files and folders CresoEdit can open from Finder ("Open With", the Dock icon, `open -a`). The
# rank `Alternate` lists CresoEdit without taking over the default app of any type. The second
# entry names common source extensions that have no system type for text.
DEV_EXTENSIONS=(
    rs toml ts tsx jsx mjs cjs vue svelte go kt kts gradle dart lua zig nix tf hcl proto
    graphql gql sql env ini cfg conf lock gitignore gitattributes editorconfig dockerfile mk
    cmake
)
DEV_EXTENSION_ITEMS=""
for extension in "${DEV_EXTENSIONS[@]}"; do
    DEV_EXTENSION_ITEMS+="                <string>${extension}</string>"$'\n'
done
DOCUMENT_TYPES="    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Text File</string>
            <key>CFBundleTypeRole</key>
            <string>Editor</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.text</string>
                <string>public.plain-text</string>
                <string>public.source-code</string>
                <string>public.script</string>
                <string>public.shell-script</string>
                <string>public.json</string>
                <string>public.xml</string>
                <string>public.yaml</string>
                <string>net.daringfireball.markdown</string>
                <string>public.comma-separated-values-text</string>
                <string>public.log</string>
            </array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Source File</string>
            <key>CFBundleTypeRole</key>
            <string>Editor</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>CFBundleTypeExtensions</key>
            <array>
${DEV_EXTENSION_ITEMS}            </array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Folder</string>
            <key>CFBundleTypeRole</key>
            <string>Viewer</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.folder</string>
            </array>
        </dict>
    </array>"

cat > "${CONTENTS_DIR}/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
${DOCUMENT_TYPES}
    <key>CFBundleDisplayName</key>
    <string>${APP_NAME}</string>
    <key>CFBundleExecutable</key>
    <string>${BIN_NAME}</string>
    <key>CFBundleIconFile</key>
    <string>${ICON_NAME}</string>
    <key>CFBundleIdentifier</key>
    <string>dev.cresoedit.app</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>${APP_NAME}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${APP_VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${APP_VERSION}</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.developer-tools</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSMicrophoneUsageDescription</key>
    <string>CresoEdit uses the microphone for voice dictation in the AI Agent composer.</string>
    <key>NSSpeechRecognitionUsageDescription</key>
    <string>CresoEdit uses macOS speech recognition for voice dictation in the AI Agent composer.</string>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
${SPARKLE_INFO}
</dict>
</plist>
EOF

addon_archive="$("$ROOT_DIR/scripts/package-color-picker.sh" "$CARGO_TARGET_DIR/bundled-addons")"
mkdir -p "${RESOURCES_DIR}/addons"
cp "$addon_archive" "${RESOURCES_DIR}/addons/creso.color-picker.zip"

if [[ -n "${SPARKLE_INFO}" ]]; then
    mkdir -p "${CONTENTS_DIR}/Helpers"
    ditto "${CRESO_SPARKLE_APP}" "${CONTENTS_DIR}/Helpers/sparkle.app"
    cp "${SPARKLE_LICENSE}" "${NOTICES_DIR}/Sparkle.txt"
fi
plutil -lint "${CONTENTS_DIR}/Info.plist"

# Local dev builds default to ad-hoc signing (`-`). Set CRESO_CODESIGN_IDENTITY
# (or run scripts/prepare-macos-release.sh) for Developer ID + Hardened Runtime.
sign_app_bundle "${BUNDLE_DIR}" "${CODESIGN_IDENTITY}" "${ENTITLEMENTS_PLIST}"

echo "==> Done! Launch with:"
echo "    open \"${BUNDLE_DIR}\""
echo "    Or copy to /Applications: cp -R \"${BUNDLE_DIR}\" /Applications/"
