#!/usr/bin/env bash
set -euo pipefail

if [[ "${1:-}" == "--help" ]]; then
    echo "Usage: $0"
    echo "Builds the voice program of Live calls (tts-server of qwentts.cpp) for this computer at the"
    echo "pinned commits and prints its path. Every file next to it belongs to it. Except on macOS, that"
    echo "includes cresoedit-whisper, which writes down speech on a graphics card. A finished build is reused until"
    echo "this script or a file it uses changes. CRESO_VOICE_JOBS limits the parallel compiler processes."
    exit 0
fi

# Update both commits together, and the license texts in licenses/qwentts.cpp.txt with them.
VOICE_REPOSITORY="https://github.com/ServeurpersoCom/qwentts.cpp.git"
VOICE_COMMIT="f7e9ad57e01b2fb6a3f55785d683e09a19cc0153"
GGML_COMMIT="9b044a1dabb929ba14444fab3fdff5ddebe067ee"
# Built with the ggml above, so check its version in whisper.cpp when updating either.
WHISPER_REPOSITORY="https://github.com/ggml-org/whisper.cpp.git"
WHISPER_COMMIT="c331e9ca30b539cb5104150cabd654b6d6cd011c"
# Headers of the Vulkan SDK 1.4.363, only to build with: distributions ship older ones, or none.
VULKAN_HEADERS_REPOSITORY="https://github.com/KhronosGroup/Vulkan-Headers.git"
VULKAN_HEADERS_COMMIT="6802bb4733b63ed5efd3adb308a6c885ef180ea1"
SPIRV_HEADERS_REPOSITORY="https://github.com/KhronosGroup/SPIRV-Headers.git"
SPIRV_HEADERS_COMMIT="496543121ce6419f23d6fa5d7194ba66c36212d2"
# Only for the shader compiler and the import library on Windows, where nothing else ships them.
VULKAN_SDK_URL="https://sdk.lunarg.com/sdk/download/1.4.363.0/windows/vulkansdk-windows-X64-1.4.363.0.exe"
VULKAN_SDK_SHA256="94a82d378f7a5e3e54c9db7d2fb7016af136e14ac0a18dbf0f2f67a36352d141"

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
OUTPUT_DIR="${CARGO_TARGET_DIR:-${ROOT_DIR}/target}/voice"
WINDOWS_PATCH="${ROOT_DIR}/scripts/cmake/voice-windows-threads.patch"
WHISPER_DIR="${ROOT_DIR}/scripts/whisper"
script_sum="$(cat "${ROOT_DIR}/scripts/build-voice.sh" "${WINDOWS_PATCH}" "${WHISPER_DIR}"/* | cksum)"
RESULT_DIR="${OUTPUT_DIR}/${VOICE_COMMIT}-${script_sum%% *}"
PROGRAM="${RESULT_DIR}/cresoedit-voice"
if [[ "${OSTYPE}" == msys* || "${OSTYPE}" == cygwin* ]]; then
    # A path that also works outside of Git Bash.
    PROGRAM="$(cygpath -m "${PROGRAM}").exe"
fi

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
    MINGW64_NT*) platform=windows ;;
    *) fail "The voice of Live calls is only built for macOS, Linux, and Windows." ;;
esac
need git Git
need cmake CMake
if [[ "${platform}" == linux ]]; then
    need glslc "glslc (package glslc or shaderc)"
    need readelf binutils
elif [[ "${platform}" == windows ]]; then
    # shellcheck source=scripts/windows-python.sh
    . "${ROOT_DIR}/scripts/windows-python.sh"
    # The LLVM installer does not add itself to PATH, and Ninja comes with Visual Studio's CMake.
    visual_studio="$("${PROGRAMFILES} (x86)/Microsoft Visual Studio/Installer/vswhere.exe" \
        -latest -products '*' -property installationPath \
        -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 Microsoft.VisualStudio.Component.VC.CMake.Project ||
        true)"
    [[ -n "${visual_studio}" ]] || fail "Install the C++ build tools of Visual Studio to build the voice of Live calls."
    PATH="$(cygpath "${PROGRAMFILES}")/LLVM/bin:${PATH}:$(cygpath "${visual_studio}")/Common7/IDE/CommonExtensions/Microsoft/CMake/Ninja"
    need clang LLVM
    need llvm-rc LLVM
    need ninja Ninja
    # Also for the helper programs of the build.
    export CC=clang CXX=clang++
fi

mkdir -p "${OUTPUT_DIR}"
work_dir="$(mktemp -d "${OUTPUT_DIR}/build.XXXXXX")"
if [[ "${platform}" == windows ]]; then
    # The form in which the compiler sees it, for the check for paths of this machine.
    work_dir="$(cygpath -m "${work_dir}")"
fi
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

# Fetches the pinned Vulkan SDK and unpacks it into a folder: no registry entries, no admin rights.
fetch_vulkan_sdk() {
    local folder="$1" setup="${work_dir}/vulkan-sdk.exe"
    curl --fail --silent --show-error --location --retry 3 --output "${setup}" "${VULKAN_SDK_URL}"
    sha256sum --check --status <<<"${VULKAN_SDK_SHA256} *${setup}" ||
        fail "The Vulkan SDK does not have the expected checksum."
    __COMPAT_LAYER=RunAsInvoker "${setup}" --root "${folder}" --accept-licenses --default-answer \
        --confirm-command install copy_only=1 >/dev/null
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
        -DCMAKE_PREFIX_PATH="${work_dir}/spirv" -DWHISPER_SOURCE_DIR="${work_dir}/whisper")
    # In the same build as the voice, because both use the same ggml libraries.
    fetch_commit "${WHISPER_REPOSITORY}" "${WHISPER_COMMIT}" "${work_dir}/whisper"
    cp -R "${WHISPER_DIR}" "${work_dir}/whisper-program"
    printf 'add_subdirectory("%s" whisper)\n' "${work_dir}/whisper-program" >>"${source_dir}/CMakeLists.txt"
    targets+=(cresoedit-whisper)
    if [[ "${platform}" == linux ]]; then
        cmake_options+=(-DCMAKE_BUILD_WITH_INSTALL_RPATH=ON "-DCMAKE_INSTALL_RPATH=\$ORIGIN")
        return
    fi
    fetch_vulkan_sdk "${work_dir}/vulkan-sdk"
    # Keeps the voice fast enough while a build keeps every processor busy.
    git -C "${source_dir}/ggml" apply --ignore-whitespace "$(cygpath -m "${WINDOWS_PATCH}")"
    # Without it, tts-server cannot open files whose path has letters outside of ASCII.
    cat >"${work_dir}/voice.manifest" <<'XML'
<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <application>
    <windowsSettings>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    </windowsSettings>
  </application>
</assembly>
XML
    # Clang instead of MSVC: faster on the processor, with code for more processors, and it can
    # leave out the paths. The C runtime is linked statically, as in the app.
    cmake_options+=(-G Ninja -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded
        -DVulkan_LIBRARY="${work_dir}/vulkan-sdk/Lib/vulkan-1.lib"
        -DVulkan_GLSLC_EXECUTABLE="${work_dir}/vulkan-sdk/Bin/glslc.exe"
        "-DCMAKE_EXE_LINKER_FLAGS=-Wl,/manifest:embed,/manifestinput:${work_dir}/voice.manifest")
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

# The code for x86 processors, of which ggml takes the best one that runs. Without AVX2 no processor
# is fast enough to speak, so one plain variant is enough to start with a graphics card. The rest are
# the ones that matter for desktop computers.
X86_VARIANTS=(x64 haswell alderlake skylakex icelake zen4)

collect_linux() {
    local file name needed variant
    cp "${build_dir}/tts-server" "${stage_dir}/cresoedit-voice"
    cp "${build_dir}/cresoedit-whisper" "${stage_dir}/"
    cp -L "${build_dir}"/bin/libwhisper.so.[0-9] "${stage_dir}/"
    # Libraries are asked for by their versioned name, the parts loaded later by the plain one.
    cp -L "${build_dir}"/libggml.so.[0-9] "${build_dir}"/libggml-base.so.[0-9] \
        "${build_dir}"/libggml-vulkan.so "${stage_dir}/"
    if [[ -f "${build_dir}/libggml-cpu-x64.so" ]]; then
        for variant in "${X86_VARIANTS[@]}"; do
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
                cresoedit-whisper:libwhisper.so.[0-9]) ;;
                *:libc.so.6 | *:libm.so.6 | *:libstdc++.so.6 | *:libgcc_s.so.1 | *:ld-linux-*) ;;
                libggml-vulkan.so:libvulkan.so.1) ;;
                *) fail "${name} of the voice needs ${needed}, which not every computer has." ;;
            esac
        done < <(readelf -d "${file}" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p')
    done
}

collect_windows() {
    local variant
    cp "${build_dir}/tts-server.exe" "${stage_dir}/cresoedit-voice.exe"
    cp "${build_dir}/cresoedit-whisper.exe" "${build_dir}/bin/whisper.dll" "${stage_dir}/"
    cp "${build_dir}"/ggml.dll "${build_dir}"/ggml-base.dll "${build_dir}"/ggml-vulkan.dll "${stage_dir}/"
    for variant in "${X86_VARIANTS[@]}"; do
        cp "${build_dir}/ggml-cpu-${variant}.dll" "${stage_dir}/"
    done
    # Both programs also run when ggml-vulkan.dll cannot be loaded because there is no Vulkan.
    python3 -I "${ROOT_DIR}/scripts/check-windows-binary.py" "${stage_dir}"/cresoedit-voice.exe \
        "${stage_dir}"/cresoedit-whisper.exe "${stage_dir}"/whisper.dll \
        "${stage_dir}"/ggml.dll "${stage_dir}"/ggml-base.dll "${stage_dir}"/ggml-cpu-*.dll \
        --optional vulkan-1.dll "${stage_dir}"/ggml-vulkan.dll
    if grep -rlF -- "$(cygpath -w "${work_dir}")" "${stage_dir}" || grep -rlaiE '[.]pdb' "${stage_dir}"; then
        fail "The files above name paths or debug files of this machine."
    fi
}

{
    fetch_commit "${VOICE_REPOSITORY}" "${VOICE_COMMIT}" "${source_dir}"
    git -C "${source_dir}" submodule --quiet update --init --depth 1 ggml
    [[ "$(git -C "${source_dir}/ggml" rev-parse HEAD)" == "${GGML_COMMIT}" ]] ||
        fail "Unexpected commit of ggml for the voice of Live calls."

    targets=(tts-server)
    platform_options
    cmake -S "${source_dir}" -B "${build_dir}" -DCMAKE_BUILD_TYPE=Release \
        -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF "${cmake_options[@]}"
    cmake --build "${build_dir}" --target "${targets[@]}" --parallel ${CRESO_VOICE_JOBS:+"${CRESO_VOICE_JOBS}"}

    "collect_${platform}"
    if grep -rlF -- "${work_dir}" "${stage_dir}"; then
        fail "The files above contain paths of this machine."
    fi
} >&2

rm -rf -- "${RESULT_DIR}"
mv "${stage_dir}" "${RESULT_DIR}"
printf '%s\n' "${PROGRAM}"
