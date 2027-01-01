#!/usr/bin/env bash
# Builds the native library of Smart Connect for the iPhone app: `build/ios/<target>/libcreso_smart.a`. Gradle runs it
# before it needs the library. Without an argument it builds for the iPhone and for the simulator. Needs a Mac with Xcode
# and Rust.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
# Xcode and a Gradle that an app started do not read the profile of the shell.
export PATH="${HOME}/.cargo/bin:${PATH}"
command -v cargo >/dev/null || { echo "error: no Rust found. Install it from https://rustup.rs; see mobile/README.md." >&2; exit 1; }
# Xcode sets these for the iPhone, but the build scripts of the libraries run on this Mac.
unset SDKROOT LIBRARY_PATH CPATH MACOSX_DEPLOYMENT_TARGET
# The same as in the Xcode project.
export IPHONEOS_DEPLOYMENT_TARGET=16.0
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-${HERE}/../../target}/smart-connect-ios"

cd "${HERE}"
[ "$#" -gt 0 ] || set -- aarch64-apple-ios aarch64-apple-ios-sim
for target in "$@"; do
    # Does nothing when it is there.
    rustup target add "${target}"
    cargo rustc --release --locked --lib --crate-type staticlib --target "${target}"
    mkdir -p "build/ios/${target}"
    # Keeps the date of an equal file, so that nothing is linked again.
    cmp -s "${CARGO_TARGET_DIR}/${target}/release/libcreso_smart_android.a" "build/ios/${target}/libcreso_smart.a" ||
        cp "${CARGO_TARGET_DIR}/${target}/release/libcreso_smart_android.a" "build/ios/${target}/libcreso_smart.a"
done
