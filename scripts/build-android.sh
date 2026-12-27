#!/usr/bin/env bash
# Builds the CresoEdit phone app (mobile/) as an APK. Needs JDK 17 or newer and the Android SDK;
# see mobile/README.md. Nothing else in this repository needs them.
#
# A release APK is only signed with a key from outside the repository, named by the environment:
#   CRESO_ANDROID_KEYSTORE, CRESO_ANDROID_KEYSTORE_PASSWORD,
#   CRESO_ANDROID_KEY_ALIAS, CRESO_ANDROID_KEY_PASSWORD
# This script never uploads anything.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
OUT_DIR="${ROOT_DIR}/target/android"

usage() {
    cat <<EOF
Usage: $0 <debug|release> [--out <dir>]

  debug          Installs next to the release app (dev.creso.edit.debug).
  release        Optimized and signed with the key from CRESO_ANDROID_KEYSTORE.
  --out <dir>    Where the APK and its .sha256 file go (default: target/android).
EOF
}

fail() {
    echo "error: $*" >&2
    exit 1
}

VARIANT=""
while [ $# -gt 0 ]; do
    case "$1" in
        debug | release) VARIANT="$1" ;;
        --out)
            [ $# -ge 2 ] || fail "--out needs a directory"
            OUT_DIR="$2"
            shift
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *)
            usage >&2
            exit 2
            ;;
    esac
    shift
done
[ -n "${VARIANT}" ] || { usage >&2; exit 2; }

[ -n "${ANDROID_HOME:-}" ] || [ -f "${ROOT_DIR}/mobile/local.properties" ] ||
    fail "set ANDROID_HOME to the Android SDK (see mobile/README.md)"

if [ "${VARIANT}" = release ]; then
    for name in CRESO_ANDROID_KEYSTORE CRESO_ANDROID_KEYSTORE_PASSWORD CRESO_ANDROID_KEY_ALIAS CRESO_ANDROID_KEY_PASSWORD; do
        [ -n "${!name:-}" ] || fail "${name} is not set. A release APK needs the release key (see mobile/README.md)."
    done
    [ -f "${CRESO_ANDROID_KEYSTORE}" ] || fail "there is no keystore at ${CRESO_ANDROID_KEYSTORE}"
    CRESO_ANDROID_KEYSTORE="$(realpath "${CRESO_ANDROID_KEYSTORE}")"
    export CRESO_ANDROID_KEYSTORE
    case "${CRESO_ANDROID_KEYSTORE}" in
        "${ROOT_DIR}"/*) fail "keep the keystore outside the repository" ;;
    esac
    TASK=":androidApp:assembleRelease"
else
    TASK=":androidApp:assembleDebug"
fi

"${ROOT_DIR}/mobile/gradlew" --project-dir "${ROOT_DIR}/mobile" "${TASK}"

BUILT="${ROOT_DIR}/mobile/androidApp/build/outputs/apk/${VARIANT}/androidApp-${VARIANT}.apk"
[ -f "${BUILT}" ] || fail "the build made no ${BUILT}"
VERSION="$(sed -n 's/^ *versionName = "\(.*\)"$/\1/p' "${ROOT_DIR}/mobile/androidApp/build.gradle.kts")"
[ -n "${VERSION}" ] || fail "no versionName in mobile/androidApp/build.gradle.kts"

SUFFIX=""
[ "${VARIANT}" = release ] || SUFFIX="-debug"
NAME="CresoEdit-${VERSION}-android${SUFFIX}.apk"
mkdir -p "${OUT_DIR}"
cp "${BUILT}" "${OUT_DIR}/${NAME}"
(cd "${OUT_DIR}" && if command -v sha256sum >/dev/null; then sha256sum "${NAME}"; else shasum -a 256 "${NAME}"; fi >"${NAME}.sha256")
echo "Built ${OUT_DIR}/${NAME}"
