#!/usr/bin/env bash
set -euo pipefail

if [[ "${1:-}" == "--help" ]]; then
    echo "Usage: $0"
    echo "Builds the voice program of Live calls (tts-server of qwentts.cpp) for this Mac at the pinned"
    echo "commit and prints its path. A finished build is reused until the pinned commit changes."
    exit 0
fi

# Update both commits together, and the license texts in licenses/qwentts.cpp.txt with them.
VOICE_REPOSITORY="https://github.com/ServeurpersoCom/qwentts.cpp.git"
VOICE_COMMIT="f7e9ad57e01b2fb6a3f55785d683e09a19cc0153"
GGML_COMMIT="9b044a1dabb929ba14444fab3fdff5ddebe067ee"

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
OUTPUT_DIR="${CARGO_TARGET_DIR:-${ROOT_DIR}/target}/voice"
PROGRAM="${OUTPUT_DIR}/${VOICE_COMMIT}/cresoedit-voice"

if [[ -x "${PROGRAM}" ]]; then
    printf '%s\n' "${PROGRAM}"
    exit 0
fi
if [[ "$(uname -s)" != Darwin ]]; then
    echo "The voice of Live calls is only built for macOS so far." >&2
    exit 1
fi
command -v cmake >/dev/null || {
    echo "Install CMake to build the voice of Live calls (brew install cmake)." >&2
    exit 1
}

mkdir -p "${OUTPUT_DIR}"
work_dir="$(mktemp -d "${OUTPUT_DIR}/build.XXXXXX")"
trap 'rm -rf -- "${work_dir}"' EXIT
source_dir="${work_dir}/source"

{
    git init --quiet "${source_dir}"
    git -C "${source_dir}" fetch --quiet --depth 1 "${VOICE_REPOSITORY}" "${VOICE_COMMIT}"
    git -C "${source_dir}" checkout --quiet --detach FETCH_HEAD
    git -C "${source_dir}" submodule --quiet update --init --depth 1 ggml
    if [[ "$(git -C "${source_dir}" rev-parse HEAD)" != "${VOICE_COMMIT}" ]] ||
        [[ "$(git -C "${source_dir}/ggml" rev-parse HEAD)" != "${GGML_COMMIT}" ]]; then
        echo "Unexpected commit for the voice of Live calls." >&2
        exit 1
    fi

    # One file without libraries of its own, for every supported Mac, and without the paths of
    # the machine that built it.
    export MACOSX_DEPLOYMENT_TARGET=13.0
    prefix_map="-ffile-prefix-map=${source_dir}=voice"
    cmake -S "${source_dir}" -B "${work_dir}/build" -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_C_FLAGS="${prefix_map}" -DCMAKE_CXX_FLAGS="${prefix_map}" \
        -DCMAKE_OBJC_FLAGS="${prefix_map}" -DBUILD_SHARED_LIBS=OFF \
        -DGGML_NATIVE=OFF -DGGML_BLAS=ON -DGGML_METAL_EMBED_LIBRARY=ON -DGGML_OPENMP=OFF
    cmake --build "${work_dir}/build" --target tts-server --parallel
} >&2

built="${work_dir}/build/tts-server"
if otool -L "${built}" | tail -n +2 | grep -qv '^[[:space:]]*/\(System/Library\|usr/lib\)/'; then
    echo "The voice program needs libraries that are not part of macOS:" >&2
    otool -L "${built}" >&2
    exit 1
fi
strip -x "${built}"
mkdir -p "$(dirname "${PROGRAM}")"
mv "${built}" "${PROGRAM}"
printf '%s\n' "${PROGRAM}"
