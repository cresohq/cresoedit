#!/usr/bin/env bash
# Tests how the share extension of the iPhone app reads and keeps shared content. Its code without the
# view also runs on the Mac, so this needs Xcode but no simulator and no signing.
set -euo pipefail

SHARE="$(cd "$(dirname "$0")/.." && pwd)/mobile/iosApp"
BUILD_DIR="$(mktemp -d)"
trap 'rm -rf -- "$BUILD_DIR"' EXIT
xcrun --sdk macosx swiftc -parse-as-library -warnings-as-errors -o "$BUILD_DIR/share-tests" \
    "$SHARE/CresoEditShare/ShareFolder.swift" "$SHARE/CresoEditShare/SharedItems.swift" "$SHARE/CresoEditShareTests/ShareTests.swift"
"$BUILD_DIR/share-tests"
