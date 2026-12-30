#!/usr/bin/env bash
# Builds the download of the `cresocli` command (crates/creso-cli) for this machine: one archive with
# the program, a README, the license, and the third-party notices, and a .sha256 file next to it.
#
#   Linux:  cresocli-X.Y.Z-linux-x86_64.tar.gz, cresocli-X.Y.Z-linux-aarch64.tar.gz
#   macOS:  cresocli-X.Y.Z-macos-arm64.tar.gz
#   Windows (Git Bash, MSVC toolchain): cresocli-X.Y.Z-windows-x86_64.zip
#
# The names start with `cresocli-`, so nothing that looks for an app package (`cresoedit…`,
# `CresoEdit…`) finds them. See docs/releasing.md.
set -euo pipefail
umask 022

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=scripts/macos-signing.sh
source "${ROOT_DIR}/scripts/macos-signing.sh"
# shellcheck source=scripts/windows-python.sh
source "${ROOT_DIR}/scripts/windows-python.sh"

usage() {
    cat <<USAGE
Usage: $0 [--out <dir>] [--unsigned]

  --out <dir>   Where the archive goes (default: target/cli-packages).
  --unsigned    macOS only: ad-hoc sign and skip notarization, for a local test. Refused when
                CRESO_RELEASE_TAG is set.

Environment variables:
  CRESO_RELEASE_TAG         Fail unless the workspace has this version (for example v1.2.3).
  CRESO_CODESIGN_IDENTITY   Developer ID Application identity (auto-detected if unique).
  CRESO_NOTARY_PROFILE      notarytool Keychain profile (default: ${CRESO_DEFAULT_NOTARY_PROFILE}).
USAGE
}

fail() {
    echo "ERROR: $*" >&2
    exit 1
}

if [[ -d "${HOME}/.cargo/bin" ]]; then
    export PATH="${HOME}/.cargo/bin:${PATH}"
fi

OUT_DIR=""
UNSIGNED=0
while [[ $# -gt 0 ]]; do
    case "$1" in
        --out) OUT_DIR="${2:?--out needs a directory}"; shift 2 ;;
        --unsigned) UNSIGNED=1; shift ;;
        -h | --help) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
done

FORMAT="tar.gz"
PROGRAM="cresocli"
case "$(uname -s)/$(uname -m)" in
    Linux/x86_64) PLATFORM="linux-x86_64"; TARGET="x86_64-unknown-linux-musl" ;;
    Linux/aarch64 | Linux/arm64) PLATFORM="linux-aarch64"; TARGET="aarch64-unknown-linux-musl" ;;
    Darwin/arm64) PLATFORM="macos-arm64"; TARGET="aarch64-apple-darwin" ;;
    MINGW*/x86_64 | MSYS*/x86_64)
        PLATFORM="windows-x86_64"; TARGET="x86_64-pc-windows-msvc"; FORMAT="zip"; PROGRAM="cresocli.exe" ;;
    *) fail "No cresocli package for $(uname -s) on $(uname -m)." ;;
esac
if [[ "${UNSIGNED}" -eq 1 && "${PLATFORM}" != macos-* ]]; then
    fail "--unsigned is for macOS; the other packages are not signed here."
fi
if [[ "${UNSIGNED}" -eq 1 && -n "${CRESO_RELEASE_TAG:-}" ]]; then
    fail "Refusing to build ${CRESO_RELEASE_TAG} unsigned."
fi

TOOLS=(cargo cargo-about python3)
case "${PLATFORM}" in
    linux-*) TOOLS+=(readelf sha256sum tar) ;;
    macos-*) TOOLS+=(codesign ditto security shasum tar xcrun) ;;
    windows-*) TOOLS+=(sha256sum) ;;
esac
for tool in "${TOOLS[@]}"; do
    command -v "${tool}" >/dev/null || fail "Missing ${tool}. See \"cresocli packages\" in docs/releasing.md."
done

package_info="$(cargo metadata --locked --no-deps --format-version 1 --manifest-path "${ROOT_DIR}/Cargo.toml" | python3 -c '
import json, sys
metadata = json.load(sys.stdin)
print(next(package["version"] for package in metadata["packages"] if package["name"] == "creso-cli"))
print(metadata["target_directory"])
' | tr -d '\r')"
VERSION="${package_info%%$'\n'*}"
TARGET_DIR="${package_info#*$'\n'}"
[[ "${VERSION}" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Expected a three-part version, got ${VERSION}."
if [[ -n "${CRESO_RELEASE_TAG:-}" && "${CRESO_RELEASE_TAG}" != "v${VERSION}" ]]; then
    fail "Release tag ${CRESO_RELEASE_TAG} does not match Cargo version ${VERSION}."
fi

# Find a missing certificate or notary profile before the build, not after it.
IDENTITY="-"
NOTARY_PROFILE="${CRESO_NOTARY_PROFILE:-${CRESO_DEFAULT_NOTARY_PROFILE}}"
if [[ "${PLATFORM}" == macos-* && "${UNSIGNED}" -eq 0 ]]; then
    IDENTITY="$(resolve_codesign_identity "${CRESO_CODESIGN_IDENTITY:-}")"
    [[ "${IDENTITY}" != "-" ]] || fail "Refusing ad-hoc signing without --unsigned."
    check_notary_profile "${NOTARY_PROFILE}"
fi

OUT_DIR="${OUT_DIR:-${TARGET_DIR}/cli-packages}"
mkdir -p "${OUT_DIR}" "${TARGET_DIR}"
OUT_DIR="$(cd -- "${OUT_DIR}" && pwd)"
WORK_DIR="$(mktemp -d "${TARGET_DIR}/cli-packaging.XXXXXX")"
trap 'rm -rf -- "${WORK_DIR}"' EXIT

echo "==> Building cresocli ${VERSION} (${TARGET})..."
case "${PLATFORM}" in
    linux-*)
        # Linked statically against musl: runs on every distribution, whatever its glibc.
        cc_variable="CC_${TARGET//-/_}"
        export "${cc_variable}=${!cc_variable:-musl-gcc}"
        command -v "${!cc_variable%% *}" >/dev/null ||
            fail "Missing ${!cc_variable} (Ubuntu: musl-tools, Arch: musl)."
        ;;
    macos-*) export MACOSX_DEPLOYMENT_TARGET=13.0 ;;
    # The static C runtime: no Visual C++ Redistributable is needed.
    windows-*) export RUSTFLAGS="${RUSTFLAGS:+${RUSTFLAGS} }-C target-feature=+crt-static" ;;
esac
BUILD_ARGS=(--locked --release --manifest-path "${ROOT_DIR}/Cargo.toml" --package creso-cli --bin cresocli)
BINARY="${TARGET_DIR}/release/${PROGRAM}"
if [[ "${PLATFORM}" != macos-* ]]; then
    BUILD_ARGS+=(--target "${TARGET}")
    BINARY="${TARGET_DIR}/${TARGET}/release/${PROGRAM}"
fi
cargo build "${BUILD_ARGS[@]}"

# One folder, so unpacking never scatters files; Homebrew steps into it by itself.
PAYLOAD="${WORK_DIR}/cresocli"
mkdir -p "${PAYLOAD}/Third-Party-Notices"
install -m 755 "${BINARY}" "${PAYLOAD}/${PROGRAM}"

echo "==> Generating third-party notices..."
cargo about generate --locked --fail --target "${TARGET}" \
    --manifest-path "${ROOT_DIR}/crates/creso-cli/Cargo.toml" \
    --output-file "${PAYLOAD}/Third-Party-Notices/Cargo.txt" "${ROOT_DIR}/licenses/dependencies.hbs"
install -m 644 "${ROOT_DIR}/LICENSE" "${PAYLOAD}/LICENSE.txt"
install -m 644 "${ROOT_DIR}/packaging/cli/README-${PLATFORM%%-*}.txt" "${PAYLOAD}/README.txt"

NAME="cresocli-${VERSION}-${PLATFORM}.${FORMAT}"
case "${PLATFORM}" in
    linux-*)
        dynamic="$(readelf --wide --program-headers --dynamic "${PAYLOAD}/cresocli")"
        if grep -E 'INTERP|\(NEEDED\)' <<<"${dynamic}"; then
            fail "cresocli must be linked statically."
        fi
        install -m 644 "${ROOT_DIR}/packaging/cli/musl.txt" "${PAYLOAD}/Third-Party-Notices/musl.txt"
        echo "==> Packing ${NAME}..."
        tar -C "${WORK_DIR}" --sort=name --owner=0 --group=0 --numeric-owner -czf "${OUT_DIR}/${NAME}" cresocli
        (cd "${OUT_DIR}" && sha256sum "${NAME}" >"${NAME}.sha256")
        ;;
    macos-*)
        echo "==> Signing cresocli..."
        sign_macho_binary "${PAYLOAD}/cresocli" "${IDENTITY}" "dev.cresoedit.cresocli"
        if [[ "${UNSIGNED}" -eq 0 ]]; then
            verify_app_signature "${PAYLOAD}/cresocli" "${IDENTITY}"
            notarize_binary "${PAYLOAD}/cresocli" "${NOTARY_PROFILE}"
        fi
        echo "==> Packing ${NAME}..."
        # Plain files only: no `._` files and no extended attributes of this Mac.
        COPYFILE_DISABLE=1 tar -C "${WORK_DIR}" --no-xattrs --uid 0 --gid 0 --numeric-owner \
            -czf "${OUT_DIR}/${NAME}" cresocli
        (cd "${OUT_DIR}" && shasum -a 256 "${NAME}" >"${NAME}.sha256")
        ;;
    windows-*)
        python3 "${ROOT_DIR}/scripts/check-windows-binary.py" --subsystem console "${PAYLOAD}/${PROGRAM}"
        echo "==> Packing ${NAME}..."
        python3 "${ROOT_DIR}/scripts/pack-zip.py" "${WORK_DIR}" cresocli "${OUT_DIR}/${NAME}"
        (cd "${OUT_DIR}" && sha256sum "${NAME}" | sed 's/ \*/  /' >"${NAME}.sha256")
        ;;
esac
echo "Done: ${OUT_DIR}/${NAME}"
