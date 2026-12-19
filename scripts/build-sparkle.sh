#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
# CRESO_SPARKLE_DIR keeps the tools in a fixed place (the release runner): the Keychain remembers
# which generate_keys and generate_appcast binaries may read the Sparkle key.
OUTPUT_DIR="${CRESO_SPARKLE_DIR:-${ROOT_DIR}/target/sparkle}"
SPARKLE_VERSION="2.10.1"
SPARKLE_COMMIT="ab7d71291238df6e0492143b120c9b696a35f603"
SOURCE_DIR="${OUTPUT_DIR}/source-${SPARKLE_VERSION}"

mkdir -p "${OUTPUT_DIR}"
if [[ ! -d "${SOURCE_DIR}/.git" ]]; then
    git clone --branch "${SPARKLE_VERSION}" --depth 1 --recurse-submodules --shallow-submodules \
        https://github.com/sparkle-project/Sparkle.git "${SOURCE_DIR}"
fi
if [[ "$(git -C "${SOURCE_DIR}" rev-parse HEAD)" != "${SPARKLE_COMMIT}" ]]; then
    echo "Unexpected commit for Sparkle ${SPARKLE_VERSION}." >&2
    exit 1
fi

# Change only the CLI bundle identifier. Sparkle's internal helpers keep their own identifiers.
sed -i '' 's/^PRODUCT_BUNDLE_IDENTIFIER = .*/PRODUCT_BUNDLE_IDENTIFIER = dev.cresoedit.sparkle-cli/' \
    "${SOURCE_DIR}/Configurations/ConfigSparkleTool.xcconfig"

# Ad-hoc only (`CODE_SIGN_IDENTITY=-`). Empty DEVELOPMENT_TEAM avoids any
# Apple team / Developer ID dependency in CI and local builds.
xcodebuild -project "${SOURCE_DIR}/Sparkle.xcodeproj" \
    -target sparkle-cli -target generate_keys -target generate_appcast \
    -configuration Release SYMROOT="${OUTPUT_DIR}" OBJROOT="${OUTPUT_DIR}/obj" \
    ARCHS=arm64 ONLY_ACTIVE_ARCH=YES MACOSX_DEPLOYMENT_TARGET=13.0 \
    CODE_SIGN_IDENTITY=- CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM= build

codesign --verify --deep --strict "${OUTPUT_DIR}/Release/sparkle.app"
cp "${SOURCE_DIR}/LICENSE" "${OUTPUT_DIR}/Release/Sparkle-LICENSE.txt"
