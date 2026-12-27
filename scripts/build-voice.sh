#!/usr/bin/env bash
set -euo pipefail

if [[ "${1:-}" == "--help" ]]; then
    echo "Usage: $0"
    echo "Builds the voice program of Live calls (tts-server of qwentts.cpp) for this computer at the"
    echo "pinned commits and prints its path. Every file next to it belongs to it. A finished build is"
    echo "reused until this script changes. CRESO_VOICE_JOBS limits the parallel compiler processes."
    exit 0
fi

# Update both commits together, and the license texts in licenses/qwentts.cpp.txt with them.
VOICE_REPOSITORY="https://github.com/ServeurpersoCom/qwentts.cpp.git"
VOICE_COMMIT="f7e9ad57e01b2fb6a3f55785d683e09a19cc0153"
GGML_COMMIT="9b044a1dabb929ba14444fab3fdff5ddebe067ee"
# Headers of the Vulkan SDK 1.4.363, only to build with: distributions ship older ones, or none.
VULKAN_HEADERS_REPOSITORY="https://github.com/KhronosGroup/Vulkan-Headers.git"
VULKAN_HEADERS_COMMIT="6802bb4733b63ed5efd3adb308a6c885ef180ea1"
SPIRV_HEADERS_REPOSITORY="https://github.com/KhronosGroup/SPIRV-Headers.git"
SPIRV_HEADERS_COMMIT="496543121ce6419f23d6fa5d7194ba66c36212d2"

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
OUTPUT_DIR="${CARGO_TARGET_DIR:-${ROOT_DIR}/target}/voice"
script_sum="$(cksum <"${ROOT_DIR}/scripts/build-voice.sh")"
RESULT_DIR="${OUTPUT_DIR}/${VOICE_COMMIT}-${script_sum%% *}"
PROGRAM="${RESULT_DIR}/cresoedit-voice"

fail() {
    echo "$*" >&2
    exit 1
}

if [[ -x "${PROGRAM}" ]]; then
    printf '%s\n' "${PROGRAM}"
    exit 0
fi

need() {
    command -v "$1" >/dev/null || fail "Install $2 to build the voice of Live calls."
}
case "$(uname -s)" in
    Darwin) platform=macos ;;
    Linux) platform=linux ;;
    *) fail "The voice of Live calls is only built for macOS and Linux so far." ;;
esac
need git Git
need cmake CMake
if [[ "${platform}" == linux ]]; then
    need glslc "glslc (package glslc or shaderc)"
    need readelf binutils
fi

mkdir -p "${OUTPUT_DIR}"
work_dir="$(mktemp -d "${OUTPUT_DIR}/build.XXXXXX")"
trap 'rm -rf -- "${work_dir}"' EXIT
source_dir="${work_dir}/source"
build_dir="${work_dir}/build"
# The finished files, moved to RESULT_DIR at the end.
stage_dir="${work_dir}/stage"
mkdir -p "${stage_dir}"

# Fetches exactly one commit of a repository into a folder.
fetch_commit() {
    local repository="$1" commit="$2" folder="$3"
    git init --quiet "${folder}"
    git -C "${folder}" fetch --quiet --depth 1 "${repository}" "${commit}"
    git -C "${folder}" checkout --quiet --detach FETCH_HEAD
    [[ "$(git -C "${folder}" rev-parse HEAD)" == "${commit}" ]] ||
        fail "Unexpected commit of ${repository}."
}

# Sets what the platform needs on top of the common CMake options.
platform_options() {
    # Not the paths of the machine that built it.
    local prefix_map="-ffile-prefix-map=${work_dir}=voice"
    cmake_options=(-DCMAKE_C_FLAGS="${prefix_map}" -DCMAKE_CXX_FLAGS="${prefix_map}")
    if [[ "${platform}" == macos ]]; then
        # One file without libraries of its own, for every supported Mac.
        export MACOSX_DEPLOYMENT_TARGET=13.0
        cmake_options+=(-DCMAKE_OBJC_FLAGS="${prefix_map}" -DBUILD_SHARED_LIBS=OFF
            -DGGML_BLAS=ON -DGGML_METAL_EMBED_LIBRARY=ON)
        return
    fi
    # The program loads the graphics part and the code for the processor when it starts, from its
    # own folder. So it also runs without libvulkan.so.1, on processors without AVX2, and still
    # fast on newer ones.
    fetch_commit "${VULKAN_HEADERS_REPOSITORY}" "${VULKAN_HEADERS_COMMIT}" "${work_dir}/vulkan-headers"
    fetch_commit "${SPIRV_HEADERS_REPOSITORY}" "${SPIRV_HEADERS_COMMIT}" "${work_dir}/spirv-headers"
    cmake -S "${work_dir}/spirv-headers" -B "${work_dir}/spirv-build" \
        -DCMAKE_INSTALL_PREFIX="${work_dir}/spirv" -DSPIRV_HEADERS_ENABLE_TESTS=OFF
    cmake --install "${work_dir}/spirv-build"
    cmake_options+=(-DBUILD_SHARED_LIBS=ON -DGGML_BACKEND_DL=ON -DGGML_CPU_ALL_VARIANTS=ON
        -DGGML_BLAS=OFF -DGGML_VULKAN=ON
        -DVulkan_INCLUDE_DIR="${work_dir}/vulkan-headers/include"
        -DCMAKE_PREFIX_PATH="${work_dir}/spirv"
        -DCMAKE_BUILD_WITH_INSTALL_RPATH=ON "-DCMAKE_INSTALL_RPATH=\$ORIGIN")
}

# Copies the built files to stage_dir, without debug information, and checks what they need.
collect_macos() {
    local program="${stage_dir}/cresoedit-voice"
    cp "${build_dir}/tts-server" "${program}"
    if otool -L "${program}" | tail -n +2 | grep -qv '^[[:space:]]*/\(System/Library\|usr/lib\)/'; then
        otool -L "${program}" >&2
        fail "The voice program needs libraries that are not part of macOS."
    fi
    strip -x "${program}"
}

collect_linux() {
    local file name needed variant
    cp "${build_dir}/tts-server" "${stage_dir}/cresoedit-voice"
    # Libraries are asked for by their versioned name, the parts loaded later by the plain one.
    cp -L "${build_dir}"/libggml.so.[0-9] "${build_dir}"/libggml-base.so.[0-9] \
        "${build_dir}"/libggml-vulkan.so "${stage_dir}/"
    # The code for the processor, of which ggml takes the best one that runs. Without AVX2 no
    # processor is fast enough to speak, so one plain variant is enough to start with a graphics
    # card. The rest are the ones that matter for desktop computers.
    if [[ -f "${build_dir}/libggml-cpu-x64.so" ]]; then
        for variant in x64 haswell alderlake skylakex icelake zen4; do
            cp "${build_dir}/libggml-cpu-${variant}.so" "${stage_dir}/"
        done
    else
        cp "${build_dir}"/libggml-cpu-*.so "${stage_dir}/"
    fi
    strip --strip-unneeded "${stage_dir}"/*
    for file in "${stage_dir}"/*; do
        name="$(basename "${file}")"
        while read -r needed; do
            case "${name}:${needed}" in
                *:libggml.so.[0-9] | *:libggml-base.so.[0-9]) ;;
                *:libc.so.6 | *:libm.so.6 | *:libstdc++.so.6 | *:libgcc_s.so.1 | *:ld-linux-*) ;;
                libggml-vulkan.so:libvulkan.so.1) ;;
                *) fail "${name} of the voice needs ${needed}, which not every computer has." ;;
            esac
        done < <(readelf -d "${file}" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p')
    done
}

{
    fetch_commit "${VOICE_REPOSITORY}" "${VOICE_COMMIT}" "${source_dir}"
    git -C "${source_dir}" submodule --quiet update --init --depth 1 ggml
    [[ "$(git -C "${source_dir}/ggml" rev-parse HEAD)" == "${GGML_COMMIT}" ]] ||
        fail "Unexpected commit of ggml for the voice of Live calls."

    platform_options
    cmake -S "${source_dir}" -B "${build_dir}" -DCMAKE_BUILD_TYPE=Release \
        -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF "${cmake_options[@]}"
    cmake --build "${build_dir}" --target tts-server --parallel ${CRESO_VOICE_JOBS:+"${CRESO_VOICE_JOBS}"}

    "collect_${platform}"
    if grep -rlF -- "${work_dir}" "${stage_dir}"; then
        fail "The files above contain paths of this machine."
    fi
} >&2

rm -rf -- "${RESULT_DIR}"
mv "${stage_dir}" "${RESULT_DIR}"
printf '%s\n' "${PROGRAM}"
