#!/usr/bin/env bash
# Builds the native library of Smart Connect for the Android app, which takes it from `build/jniLibs`. Needs the
# Android NDK and the Rust targets; README.md has the commands.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
SDK="${ANDROID_HOME:-$(sed -n 's/^sdk\.dir=//p' "${HERE}/../local.properties" 2>/dev/null || true)}"
[ -n "${SDK}" ] || { echo "error: set ANDROID_HOME to the Android SDK" >&2; exit 1; }
NDK="${ANDROID_NDK_HOME:-$(find "${SDK}/ndk" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | sort -V | tail -1)}"
[ -d "${NDK}" ] || { echo "error: no Android NDK in ${SDK}/ndk" >&2; exit 1; }
BIN="$(echo "${NDK}"/toolchains/llvm/prebuilt/*/bin)"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-${HERE}/../../target}/smart-connect-android"

# Does nothing for the ones that are there.
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android

build() {
    local target="$1" abi="$2" clang="${3:-$1}26-clang" name
    name="$(echo "${target}" | tr '-' '_')"
    export "CC_${name}=${BIN}/${clang}" "AR_${name}=${BIN}/llvm-ar"
    export "CARGO_TARGET_$(echo "${name}" | tr '[:lower:]' '[:upper:]')_LINKER=${BIN}/${clang}"
    # Devices with pages of 16 KiB do not load it otherwise.
    export "CARGO_TARGET_$(echo "${name}" | tr '[:lower:]' '[:upper:]')_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384"
    cargo build --release --locked --manifest-path "${HERE}/Cargo.toml" --target "${target}"
    mkdir -p "${HERE}/build/jniLibs/${abi}"
    cp "${CARGO_TARGET_DIR}/${target}/release/libcreso_smart_android.so" "${HERE}/build/jniLibs/${abi}/libcreso_smart_android.so"
}

build aarch64-linux-android arm64-v8a
# Older phones with 32 bits.
build armv7-linux-androideabi armeabi-v7a armv7a-linux-androideabi
# The emulator.
build x86_64-linux-android x86_64
echo "Built ${HERE}/build/jniLibs"
