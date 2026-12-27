#!/usr/bin/env bash
# Builds the Windows x64 packages of CresoEdit: the portable .zip and the per-user setup program,
# each with a .sha256 file next to it. Run it in Git Bash on Windows x64 with the MSVC toolchain.
#
# cresoedit-<version>-windows-x86_64-setup.exe is crates/creso-setup's program with the .zip
# appended unchanged; it installs into %LOCALAPPDATA%\Programs\CresoEdit without admin rights.
#
# Layout of cresoedit-<version>-windows-x86_64.zip:
#   CresoEdit/cresoedit.exe          the app (Windows subsystem: no console window)
#   CresoEdit/bin/cresoedit.exe      the same program for terminals and the Creso Pilot checks gate
#   CresoEdit/cresoedit-voice.exe    the voice of Live calls, and its ggml*.dll
#   CresoEdit/cresoedit-whisper.exe  Whisper for graphics cards, with whisper.dll and the same ggml*.dll
#   CresoEdit/addons/                add-ons that ship with the app (Color Picker)
#   CresoEdit/LICENSE.txt, Third-Party-Notices/
#
# All of them link the C runtime statically, so no Visual C++ Redistributable is needed. Nothing
# is signed and nothing is published. See docs/releasing.md.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=scripts/windows-python.sh
. "${ROOT_DIR}/scripts/windows-python.sh"
APP_PACKAGE="creso-app"
BIN_NAME="cresoedit"
TRIPLE="x86_64-pc-windows-msvc"
ARCH="x86_64"
COLOR_PICKER_ID="creso.color-picker"

usage() {
    cat <<EOF
Usage: $0 [--out <dir>]

  --out <dir>   Where the package goes (default: <target dir>/windows-packages).
EOF
}

OUT_DIR=""
while [ $# -gt 0 ]; do
    case "$1" in
        --out) OUT_DIR="${2:?--out needs a directory}"; shift 2 ;;
        -h | --help) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
done

case "${OSTYPE:-}" in
    msys* | cygwin*) ;;
    *) echo "The Windows package is built in Git Bash on Windows." >&2; exit 1 ;;
esac
case "$(uname -m)" in
    x86_64) ;;
    *) echo "The Windows package is built on x86_64 Windows, not $(uname -m)." >&2; exit 1 ;;
esac

need() {
    local tool
    for tool in "$@"; do
        if ! command -v "${tool}" >/dev/null 2>&1; then
            echo "Missing tool: ${tool}" >&2
            exit 1
        fi
    done
}
need cargo sha256sum powershell.exe cmake curl
if ! command -v cargo-about >/dev/null 2>&1; then
    echo "Install cargo-about with: cargo install --locked --features cli cargo-about --version 0.9.3" >&2
    exit 1
fi

package_info="$(cargo metadata --locked --no-deps --format-version 1 --manifest-path "${ROOT_DIR}/Cargo.toml" | python3 -c '
import json, sys
metadata = json.load(sys.stdin)
print(next(package["version"] for package in metadata["packages"] if package["name"] == sys.argv[1]))
print(metadata["target_directory"])
' "${APP_PACKAGE}")"
APP_VERSION="${package_info%%$'\n'*}"
TARGET_DIR="${package_info#*$'\n'}"
TARGET_DIR="${TARGET_DIR%$'\r'}"
APP_VERSION="${APP_VERSION%$'\r'}"
if [[ ! "${APP_VERSION}" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "Expected a three-part CresoEdit version, got ${APP_VERSION}." >&2
    exit 1
fi
if [[ -n "${CRESO_RELEASE_TAG:-}" && "${CRESO_RELEASE_TAG}" != "v${APP_VERSION}" ]]; then
    echo "Release tag ${CRESO_RELEASE_TAG} does not match Cargo version ${APP_VERSION}." >&2
    exit 1
fi

OUT_DIR="${OUT_DIR:-${TARGET_DIR}/windows-packages}"
WORK_DIR="${TARGET_DIR}/windows-packaging"
STAGE_DIR="${WORK_DIR}/stage"
APP_DIR="${STAGE_DIR}/CresoEdit"
rm -rf "${STAGE_DIR}"
mkdir -p "${APP_DIR}/bin" "${APP_DIR}/addons" "${APP_DIR}/Third-Party-Notices" "${OUT_DIR}"
OUT_DIR="$(cd -- "${OUT_DIR}" && pwd)"

# The static C runtime for everything built for the target. With an explicit --target, RUSTFLAGS
# leaves build scripts and proc macros alone; the cc and cmake crates pick /MT from it.
export RUSTFLAGS="${RUSTFLAGS:+${RUSTFLAGS} }-C target-feature=+crt-static"

# Builds the app binary and prints its path and the Whisper build folder.
build_app() {
    local messages="$1"
    cargo build --locked --release --target "${TRIPLE}" --manifest-path "${ROOT_DIR}/Cargo.toml" \
        --package "${APP_PACKAGE}" --bin "${BIN_NAME}" \
        --message-format=json-render-diagnostics >"${messages}"
    python3 - "${messages}" "${BIN_NAME}" <<'PY'
import json, sys

binary = whisper_out = ""
with open(sys.argv[1], encoding="utf-8") as messages:
    for line in messages:
        try:
            message = json.loads(line)
        except ValueError:
            continue
        reason = message.get("reason")
        if reason == "compiler-artifact" and message.get("executable"):
            if message["target"]["name"] == sys.argv[2]:
                binary = message["executable"]
        elif reason == "build-script-executed" and "whisper-rs-sys" in message["package_id"]:
            whisper_out = message["out_dir"]
print(binary)
print(whisper_out)
PY
}

# Cargo does not rebuild whisper.cpp when .cargo/config.toml changes, so drop a cached build made
# without the optimization flags.
for cache in "${TARGET_DIR}/${TRIPLE}/release/build"/whisper-rs-sys-*/out/build/CMakeCache.txt; do
    if [ -f "${cache}" ] && ! grep -q '^CRESO_WHISPER_RELEASE_FLAGS:STRING=.*/O2' "${cache}"; then
        cargo clean --locked --release --target "${TRIPLE}" --manifest-path "${ROOT_DIR}/Cargo.toml" \
            --package whisper-rs-sys
        break
    fi
done

echo "==> Building ${BIN_NAME} (${TRIPLE})..."
{
    IFS= read -r CONSOLE_BINARY
    IFS= read -r WHISPER_OUT
} < <(build_app "${WORK_DIR}/cargo-messages.json" | tr -d '\r')
install -m 755 "${CONSOLE_BINARY}" "${APP_DIR}/bin/${BIN_NAME}.exe"

# The app is the same program for the Windows subsystem, so the Explorer and the Start menu open it
# without a console window. Only the subsystem field of the PE header differs (what
# `editbin /SUBSYSTEM:WINDOWS` changes); the entry point stays mainCRTStartup. Linking twice would
# rebuild the workspace each time.
python3 "${ROOT_DIR}/scripts/check-windows-binary.py" --set-gui-subsystem \
    "${CONSOLE_BINARY}" "${APP_DIR}/${BIN_NAME}.exe"

whisper_cache="${WHISPER_OUT}/build/CMakeCache.txt"
if [ ! -f "${whisper_cache}" ] || ! grep -qx 'GGML_NATIVE:BOOL=OFF' "${whisper_cache}" \
    || ! grep -qx 'GGML_AVX512:BOOL=OFF' "${whisper_cache}" \
    || ! grep -qx 'GGML_AVX_VNNI:BOOL=OFF' "${whisper_cache}"; then
    echo "whisper-rs-sys must be built with GGML_NATIVE, AVX-512 and AVX-VNNI off (portable CPU baseline); check .cargo/config.toml." >&2
    exit 1
fi

if ! grep -q '^CRESO_WHISPER_RELEASE_FLAGS:STRING=.*/O2' "${whisper_cache}"; then
    echo "whisper-rs-sys was built without /O2, which makes dictation about ten times slower; run 'cargo clean -p whisper-rs-sys --release --target ${TRIPLE}' and check scripts/cmake/whisper-msvc-release.cmake." >&2
    exit 1
fi

echo "==> Building the Color Picker add-on..."
cargo build --locked --release --target "${TRIPLE}" --manifest-path "${ROOT_DIR}/Cargo.toml" \
    --package creso-color-picker
# package-addon.py prints the path of the versioned archive; the app looks for the plain name.
addon_archive="$(python3 "${ROOT_DIR}/scripts/package-addon.py" \
    "${ROOT_DIR}/extensions/color-picker/extension.toml" "${WORK_DIR}/addons" \
    --native "${TARGET_DIR}/${TRIPLE}/release/creso-color-picker.exe" | tail -n 1 | tr -d '\r')"
install -m 644 "${addon_archive}" "${APP_DIR}/addons/${COLOR_PICKER_ID}.zip"

echo "==> Building the voice of Live calls..."
VOICE_PROGRAM="$(CARGO_TARGET_DIR="${TARGET_DIR}" "${ROOT_DIR}/scripts/build-voice.sh" | tr -d '\r')"
install -m 755 "$(dirname "${VOICE_PROGRAM}")"/* "${APP_DIR}/"

echo "==> Generating third-party notices..."
cargo about generate --locked --fail --workspace --target "${TRIPLE}" \
    --manifest-path "${ROOT_DIR}/Cargo.toml" --output-file "${APP_DIR}/Third-Party-Notices/Cargo.txt" \
    "${ROOT_DIR}/licenses/dependencies.hbs"
# The GPL asks for its text next to every copy.
install -m 644 "${ROOT_DIR}/LICENSE" "${APP_DIR}/LICENSE.txt"
install -m 644 "${ROOT_DIR}/licenses/"*.txt "${APP_DIR}/Third-Party-Notices/"
install -m 644 "${ROOT_DIR}/crates/creso-ui/assets/sidebar/LICENSE.txt" \
    "${APP_DIR}/Third-Party-Notices/Codicons.txt"
install -m 644 "${ROOT_DIR}/crates/creso-ui/assets/icon-packs/vscode-icons-mac/LICENSE.txt" \
    "${APP_DIR}/Third-Party-Notices/VS-Code-Icons.txt"

echo "==> Checking the binaries..."
python3 "${ROOT_DIR}/scripts/check-windows-binary.py" \
    --subsystem gui "${APP_DIR}/${BIN_NAME}.exe" \
    --subsystem console "${APP_DIR}/bin/${BIN_NAME}.exe" \
    "${TARGET_DIR}/${TRIPLE}/release/creso-color-picker.exe"
"${ROOT_DIR}/scripts/check-windows-voice.sh" "${APP_DIR}"
# Explorer reads the version from the resource the build script embeds.
for exe in "${APP_DIR}/${BIN_NAME}.exe" "${APP_DIR}/bin/${BIN_NAME}.exe"; do
    # The path goes through the environment: a quote in it must not end the PowerShell string.
    shown="$(CRESO_CHECK_EXE="$(cygpath -w "${exe}")" powershell.exe -NoProfile -Command \
        '(Get-Item -LiteralPath $env:CRESO_CHECK_EXE).VersionInfo.ProductVersion' | tr -d '\r')"
    if [ "${shown}" != "${APP_VERSION}" ]; then
        echo "${exe} shows version '${shown}' instead of ${APP_VERSION}." >&2
        exit 1
    fi
done

NAME="${BIN_NAME}-${APP_VERSION}-windows-${ARCH}.zip"
echo "==> Packing ${NAME}..."
rm -f "${OUT_DIR}/${NAME}" "${OUT_DIR}/${NAME}.sha256"
python3 - "${STAGE_DIR}" "CresoEdit" "${OUT_DIR}/${NAME}" <<'PY'
import os, sys, time, zipfile

stage, top, output = sys.argv[1:4]
epoch = int(os.environ.get("SOURCE_DATE_EPOCH", time.time()))
stamp = time.gmtime(max(epoch, 315532800))[:6]
paths = []
for folder, dirs, files in os.walk(os.path.join(stage, top)):
    dirs.sort()
    paths.extend(os.path.join(folder, name) for name in sorted(files))
with zipfile.ZipFile(output, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
    for path in paths:
        name = os.path.relpath(path, stage).replace(os.sep, "/")
        info = zipfile.ZipInfo(name, stamp)
        info.compress_type = zipfile.ZIP_DEFLATED
        info.external_attr = 0o644 << 16
        with open(path, "rb") as source:
            archive.writestr(info, source.read())
PY
(cd "${OUT_DIR}" && sha256sum "${NAME}" >"${NAME}.sha256")
echo "    ${OUT_DIR}/${NAME}"

echo "==> Building the setup program..."
cargo build --locked --release --target "${TRIPLE}" --manifest-path "${ROOT_DIR}/Cargo.toml" \
    --package creso-setup --bin cresoedit-setup
SETUP_PROGRAM="${TARGET_DIR}/${TRIPLE}/release/cresoedit-setup.exe"
python3 "${ROOT_DIR}/scripts/check-windows-binary.py" --subsystem console "${SETUP_PROGRAM}"
SETUP_NAME="${BIN_NAME}-${APP_VERSION}-windows-${ARCH}-setup.exe"
rm -f "${OUT_DIR}/${SETUP_NAME}" "${OUT_DIR}/${SETUP_NAME}.sha256"
# The setup program finds the archive behind itself; the uninstaller it leaves is its own front part.
cat "${SETUP_PROGRAM}" "${OUT_DIR}/${NAME}" >"${OUT_DIR}/${SETUP_NAME}"
shown="$("${OUT_DIR}/${SETUP_NAME}" --version | tr -d '\r')"
if [ "${shown}" != "${APP_VERSION}" ]; then
    echo "${SETUP_NAME} reports version '${shown}' instead of ${APP_VERSION}." >&2
    exit 1
fi
(cd "${OUT_DIR}" && sha256sum "${SETUP_NAME}" >"${SETUP_NAME}.sha256")
echo "    ${OUT_DIR}/${SETUP_NAME}"

# In-app updates on Windows install only a setup program signed with the release key the app
# pins (creso-update's WINDOWS_RELEASE_KEY). Signing is opt-in: CRESO_WINDOWS_SIGNING_KEY names a
# minisign secret key file (an encrypted one takes its password from CRESO_SIGNING_PASSWORD).
rm -f "${OUT_DIR}/${SETUP_NAME}.minisig"
if [ -n "${CRESO_WINDOWS_SIGNING_KEY:-}" ]; then
    echo "==> Signing the setup program..."
    cargo run --locked --quiet --manifest-path "${ROOT_DIR}/Cargo.toml" -p creso-update \
        --example sign_setup -- sign "${CRESO_WINDOWS_SIGNING_KEY}" "${OUT_DIR}/${SETUP_NAME}"
else
    echo "    (not signed: set CRESO_WINDOWS_SIGNING_KEY to sign it for in-app updates)"
fi

rm -rf "${STAGE_DIR}"
echo "Done. The packages for CresoEdit ${APP_VERSION} (Windows ${ARCH}) are in ${OUT_DIR}."
