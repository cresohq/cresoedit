#!/usr/bin/env bash
# Builds the Linux packages of CresoEdit for this machine's architecture: an AppImage, a .deb,
# a pacman package and a .tar.gz, each with a .sha256 file next to it. The AppImage also gets a .zsync file for
# AppImageUpdate.
#
# The in-app updater (crates/creso-update) relies on the file names and on the layout written
# here. Keep both in step. See docs/releasing.md.
set -euo pipefail
umask 022

if [ -d "${HOME}/.cargo/bin" ]; then
    export PATH="${HOME}/.cargo/bin:${PATH}"
fi

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
PACKAGING_DIR="${ROOT_DIR}/packaging/linux"
APP_PACKAGE="creso-app"
BIN_NAME="cresoedit"
APP_ID="dev.cresoedit.app"
# Mirrors GITHUB_OWNER in crates/creso-extensions/src/addons/catalog.rs.
GITHUB_OWNER="cresohq"
GITHUB_REPO="cresoedit"
ICON_SOURCE="${ROOT_DIR}/assets/branding/app-icons/creso-sand.png"
ICON_SIZES=(16 24 32 48 64 128 256 512)

# Keyboard libraries that not every desktop installs. The AppImage and the archive carry their own
# copies in lib/cresoedit/lib, where the rpath of the binary finds them. The .deb and the pacman
# package depend on the system packages instead.
BUNDLED_LIBRARIES=(libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1)
# Their license texts are in packaging/linux/licenses and go into the same packages.
# DT_RPATH (not RUNPATH), so the copies also find each other.
# shellcheck disable=SC2016  # $ORIGIN is for the dynamic linker, not for the shell.
RPATH_LINK_ARG='link-arg=-Wl,--disable-new-dtags,-rpath,$ORIGIN/lib'

# AppImage tooling, pinned by checksum (github.com/AppImage/appimagetool and type2-runtime).
APPIMAGETOOL_VERSION="1.9.1"
APPIMAGE_RUNTIME_VERSION="20251108"
declare -A APPIMAGETOOL_SHA256=(
    [x86_64]="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"
    [aarch64]="f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158"
)
declare -A APPIMAGE_RUNTIME_SHA256=(
    [x86_64]="2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"
    [aarch64]="00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444"
)
# The runtime's LICENSE file at the same tag. It names the libraries linked into the runtime.
APPIMAGE_RUNTIME_LICENSE_SHA256="aa154fc9070614bbe7921f89db11efd1dba7a1f3a41685958110e2230f9c0ca1"

usage() {
    cat <<EOF
Usage: $0 [--out <dir>] [--formats <list>] [--binary <file>]

  --out <dir>          Where the packages go (default: dist/linux).
  --formats <list>     Comma-separated: appimage, deb, pacman, tar.gz (default: all four).
  --binary <file>      Package this binary instead of building the release binary. It must be
                       linked with "-C ${RPATH_LINK_ARG}".
EOF
}

OUT_DIR="${ROOT_DIR}/dist/linux"
FORMATS="appimage,deb,pacman,tar.gz"
BINARY=""
while [ $# -gt 0 ]; do
    case "$1" in
        --out) OUT_DIR="${2:?--out needs a directory}"; shift 2 ;;
        --formats) FORMATS="${2:?--formats needs a list}"; shift 2 ;;
        --binary) BINARY="${2:?--binary needs a file}"; shift 2 ;;
        -h | --help) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
done
for format in ${FORMATS//,/ }; do
    case "${format}" in
        appimage | deb | pacman | tar.gz) ;;
        *) echo "Unknown format: ${format}" >&2; exit 2 ;;
    esac
done
wants() { [[ ",${FORMATS}," == *",$1,"* ]]; }

if [ "$(uname -s)" != "Linux" ]; then
    echo "The Linux packages are built on Linux." >&2
    exit 1
fi
case "$(uname -m)" in
    x86_64) ARCH="x86_64"; DEB_ARCH="amd64" ;;
    aarch64 | arm64) ARCH="aarch64"; DEB_ARCH="arm64" ;;
    *) echo "No CresoEdit packages for $(uname -m)." >&2; exit 1 ;;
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
need cargo python3 tar sha256sum ldd cmake glslc nm c++filt
if wants deb; then need ar md5sum; fi
if wants pacman; then need bsdtar gzip zstd; fi
if wants appimage; then need curl; fi
if command -v magick >/dev/null 2>&1; then
    IMAGEMAGICK=(magick)
elif command -v convert >/dev/null 2>&1; then
    IMAGEMAGICK=(convert)
else
    echo "Missing tool: ImageMagick (magick or convert) for the icons" >&2
    exit 1
fi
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
if [[ ! "${APP_VERSION}" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "Expected a three-part CresoEdit version, got ${APP_VERSION}." >&2
    exit 1
fi
if [[ -n "${CRESO_RELEASE_TAG:-}" && "${CRESO_RELEASE_TAG}" != "v${APP_VERSION}" ]]; then
    echo "Release tag ${CRESO_RELEASE_TAG} does not match Cargo version ${APP_VERSION}." >&2
    exit 1
fi

WORK_DIR="${TARGET_DIR}/linux-packaging"
STAGE_DIR="${WORK_DIR}/stage"
TOOLS_DIR="${WORK_DIR}/tools"
rm -rf "${STAGE_DIR}"
mkdir -p "${STAGE_DIR}" "${TOOLS_DIR}" "${OUT_DIR}"
OUT_DIR="$(cd -- "${OUT_DIR}" && pwd)"

RELEASE_DATE="$(date -u ${SOURCE_DATE_EPOCH:+--date="@${SOURCE_DATE_EPOCH}"} +%Y-%m-%d)"

# AppStream metadata for software centers, with this release's version and date filled in.
METAINFO="${WORK_DIR}/${APP_ID}.metainfo.xml"
sed -e "s/@VERSION@/${APP_VERSION}/g" -e "s/@DATE@/${RELEASE_DATE}/g" \
    "${PACKAGING_DIR}/${APP_ID}.metainfo.xml" >"${METAINFO}"
if command -v appstreamcli >/dev/null 2>&1; then
    # --no-net: the screenshot URLs point at main, which a release branch may not have pushed yet.
    appstreamcli validate --pedantic --no-net "${METAINFO}"
else
    echo "appstreamcli is not installed; skipping the AppStream metadata check." >&2
fi

if [ -z "${BINARY}" ]; then
    echo "==> Building release binary (${BIN_NAME})..."
    messages="${WORK_DIR}/cargo-messages.json"
    # Rust links with lld on x86-64 only, and the function order needs it (docs/performance.md).
    if [ "${ARCH}" = x86_64 ]; then export CRESO_REQUIRE_FUNCTION_ORDER=1; fi
    cargo rustc --locked --release --manifest-path "${ROOT_DIR}/Cargo.toml" \
        --package "${APP_PACKAGE}" --bin "${BIN_NAME}" \
        --message-format=json-render-diagnostics -- -C "${RPATH_LINK_ARG}" \
        -C linker="${ROOT_DIR}/scripts/link-ordered.py" >"${messages}"
    # Locate the executable and the Whisper build folder from Cargo messages.
    build_info="$(python3 - "${messages}" "${BIN_NAME}" <<'PY'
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
        elif reason == "build-script-executed":
            pkg = message["package_id"]
            if "whisper-rs-sys" in pkg:
                whisper_out = message["out_dir"]
print(binary)
print(whisper_out)
PY
)"
    {
        IFS= read -r BINARY
        IFS= read -r WHISPER_OUT
    } <<<"${build_info}"
    whisper_cache="${WHISPER_OUT}/build/CMakeCache.txt"
    if [ ! -f "${whisper_cache}" ] || ! grep -qx 'GGML_NATIVE:BOOL=OFF' "${whisper_cache}"; then
        echo "whisper-rs-sys must be built with GGML_NATIVE=OFF (portable CPU baseline); check .cargo/config.toml." >&2
        exit 1
    fi
    if [ "${ARCH}" = "x86_64" ]; then
        if ! grep -qx 'GGML_AVX512:BOOL=OFF' "${whisper_cache}" \
            || ! grep -qx 'GGML_AVX_VNNI:BOOL=OFF' "${whisper_cache}"; then
            echo "whisper-rs-sys on x86_64 must disable AVX-512 and AVX-VNNI to avoid SIGILL on CPUs without them." >&2
            exit 1
        fi
    fi
fi
if [ ! -x "${BINARY}" ]; then
    echo "No binary at '${BINARY}'." >&2
    exit 1
fi

echo "==> Building the voice of Live calls..."
VOICE_PROGRAM="$(CARGO_TARGET_DIR="${TARGET_DIR}" "${ROOT_DIR}/scripts/build-voice.sh")"

echo "==> Generating third-party notices..."
NOTICES="${WORK_DIR}/third-party-notices.txt"
cargo about generate --locked --fail --workspace --target "${ARCH}-unknown-linux-gnu" \
    --manifest-path "${ROOT_DIR}/Cargo.toml" --output-file "${NOTICES}" \
    "${ROOT_DIR}/licenses/dependencies.hbs"

echo "==> Rendering icons..."
ICONS_DIR="${STAGE_DIR}/icons"
for size in "${ICON_SIZES[@]}"; do
    mkdir -p "${ICONS_DIR}/${size}x${size}/apps"
    "${IMAGEMAGICK[@]}" "${ICON_SOURCE}" -resize "${size}x${size}" -strip \
        "${ICONS_DIR}/${size}x${size}/apps/${BIN_NAME}.png"
done

# Fills a prefix (usr/ in the .deb, the pacman package and the AppImage, cresoedit/ in the archive):
#   bin/cresoedit -> ../lib/cresoedit/cresoedit
#   lib/cresoedit/   the binary, the voice of Live calls (cresoedit-voice and its libggml*.so), and
#                    the marker that tells the updater the package kind
#   share/           desktop entry, icons, AppStream metadata, license and notices
assemble_prefix() {
    local prefix="$1" kind="$2" bundle_libraries="$3"
    local payload="${prefix}/lib/${BIN_NAME}" docs="${prefix}/share/doc/${BIN_NAME}"
    mkdir -p "${prefix}/bin" "${payload}" "${docs}/Third-Party-Notices" \
        "${prefix}/share/applications" "${prefix}/share/icons/hicolor" "${prefix}/share/metainfo"

    install -m 755 "${BINARY}" "${payload}/${BIN_NAME}"
    install -m 755 "$(dirname "${VOICE_PROGRAM}")"/* "${payload}/"
    ln -s "../lib/${BIN_NAME}/${BIN_NAME}" "${prefix}/bin/${BIN_NAME}"
    printf '%s\n' "${kind}" >"${payload}/package-kind"

    if [ "${bundle_libraries}" = "yes" ]; then
        mkdir -p "${payload}/lib"
        local library path
        for library in "${BUNDLED_LIBRARIES[@]}"; do
            path="$(ldd "${BINARY}" | awk -v name="${library}" '$1 == name { print $3 }')"
            if [ ! -f "${path}" ]; then
                echo "The binary does not load ${library}; cannot bundle it." >&2
                exit 1
            fi
            install -m 644 "${path}" "${payload}/lib/${library}"
        done
        install -m 644 "${PACKAGING_DIR}/licenses/"*.txt "${docs}/Third-Party-Notices/"
    fi

    install -m 644 "${PACKAGING_DIR}/${BIN_NAME}.desktop" "${prefix}/share/applications/${BIN_NAME}.desktop"
    cp -R "${ICONS_DIR}/." "${prefix}/share/icons/hicolor/"
    install -m 644 "${METAINFO}" "${prefix}/share/metainfo/${APP_ID}.metainfo.xml"

    # The GPL asks for its text next to every copy.
    install -m 644 "${PACKAGING_DIR}/copyright" "${docs}/copyright"
    install -m 644 "${ROOT_DIR}/LICENSE" "${docs}/LICENSE.txt"
    install -m 644 "${NOTICES}" "${docs}/Third-Party-Notices/Cargo.txt"
    install -m 644 "${ROOT_DIR}/licenses/"*.txt "${docs}/Third-Party-Notices/"
    install -m 644 "${ROOT_DIR}/crates/creso-ui/assets/sidebar/LICENSE.txt" \
        "${docs}/Third-Party-Notices/Codicons.txt"
    install -m 644 "${ROOT_DIR}/crates/creso-ui/assets/icon-packs/vscode-icons-mac/LICENSE.txt" \
        "${docs}/Third-Party-Notices/VS-Code-Icons.txt"
}

# Writes NAME.sha256 next to a package, in the format of `sha256sum`.
write_checksum() {
    local name="$1"
    (cd "${OUT_DIR}" && sha256sum "${name}" >"${name}.sha256")
    echo "    ${OUT_DIR}/${name}"
}

# A tar archive with root as the owner and a stable order.
archive() {
    local dir="$1" file="$2"
    shift 2
    tar -C "${dir}" --sort=name --owner=0 --group=0 --numeric-owner -czf "${file}" "$@"
}

build_tarball() {
    local name="${BIN_NAME}-${APP_VERSION}-linux-${ARCH}.tar.gz"
    echo "==> Packing ${name}..."
    assemble_prefix "${STAGE_DIR}/tar/${BIN_NAME}" "tar.gz" yes
    archive "${STAGE_DIR}/tar" "${OUT_DIR}/${name}" "${BIN_NAME}"
    write_checksum "${name}"
}

build_deb() {
    local name="${BIN_NAME}_${APP_VERSION}_${DEB_ARCH}.deb"
    local root="${STAGE_DIR}/deb/root" control="${STAGE_DIR}/deb/control"
    echo "==> Packing ${name}..."
    assemble_prefix "${root}/usr" "deb" no
    mkdir -p "${control}"
    cat >"${control}/control" <<EOF
Package: ${BIN_NAME}
Version: ${APP_VERSION}
Architecture: ${DEB_ARCH}
Maintainer: CresoEdit <cresohq@users.noreply.github.com>
Installed-Size: $(du -sk "${root}" | cut -f1)
Depends: libc6 (>= ${GLIBC_VERSION}), libgcc-s1, libstdc++6, libasound2, libxcb1, libxcb-xkb1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libvulkan1
Recommends: mesa-vulkan-drivers | vulkan-icd, libegl1, libwayland-egl1, pipewire-alsa | libasound2-plugins, xdg-desktop-portal, xdg-utils, git, libnotify-bin
Section: editors
Priority: optional
Homepage: https://github.com/${GITHUB_OWNER}/${GITHUB_REPO}
Description: GPU-rendered code editor with coding agents side by side
 CresoEdit is a native code editor built in Rust. Write code with Codex,
 Claude Code, Cursor and more coding agents side by side, or let Creso Pilot
 turn your GitHub issues into pull requests.
EOF
    (cd "${root}" && find . -type f -printf '%P\0' | sort -z | xargs -0 md5sum) >"${control}/md5sums"
    archive "${control}" "${STAGE_DIR}/deb/control.tar.gz" ./control ./md5sums
    archive "${root}" "${STAGE_DIR}/deb/data.tar.gz" .
    printf '2.0\n' >"${STAGE_DIR}/deb/debian-binary"
    rm -f "${OUT_DIR}/${name}"
    # The order of the three members is part of the format.
    (cd "${STAGE_DIR}/deb" && ar rc "${OUT_DIR}/${name}" debian-binary control.tar.gz data.tar.gz)
    write_checksum "${name}"
}

# A pacman package without makepkg, which only exists on Arch. pacman owns the
# files: CresoEdit downloads an update and shows the command that installs it.
build_pacman() {
    local version="${APP_VERSION}-1"
    local name="${BIN_NAME}-${version}-${ARCH}.pkg.tar.zst"
    local root="${STAGE_DIR}/pacman" build_date
    build_date="${SOURCE_DATE_EPOCH:-$(date +%s)}"
    echo "==> Packing ${name}..."
    assemble_prefix "${root}/usr" "pacman" no
    install -Dm644 "${ROOT_DIR}/LICENSE" "${root}/usr/share/licenses/${BIN_NAME}/LICENSE"
    cat >"${root}/.PKGINFO" <<EOF
pkgname = ${BIN_NAME}
pkgbase = ${BIN_NAME}
xdata = pkgtype=pkg
pkgver = ${version}
pkgdesc = GPU-rendered code editor with coding agents side by side
url = https://github.com/${GITHUB_OWNER}/${GITHUB_REPO}
builddate = ${build_date}
packager = CresoEdit <cresohq@users.noreply.github.com>
size = $(du -sb --apparent-size "${root}/usr" | cut -f1)
arch = ${ARCH}
license = GPL-3.0-or-later
depend = glibc>=${GLIBC_VERSION}
depend = gcc-libs
depend = alsa-lib
depend = libxcb
depend = libxkbcommon
depend = libxkbcommon-x11
depend = wayland
depend = vulkan-icd-loader
optdepend = ffmpeg: video playback
optdepend = git: Git integration
optdepend = github-cli: pull requests and issues
optdepend = libnotify: desktop notifications
optdepend = xdg-desktop-portal: file dialogs
EOF
    # One time for all files, so that `pacman -Qkk` finds the times .MTREE names.
    find "${root}" -exec touch --no-dereference --date="@${build_date}" {} +
    (cd "${root}" && find .PKGINFO usr -print0 | LC_ALL=C sort -z \
        | LC_ALL=C bsdtar -cnf - --format=mtree --uid 0 --gid 0 \
            --options='!all,use-set,type,uid,gid,mode,time,size,sha256,link' \
            --null --files-from - | gzip -9n >.MTREE)
    touch --date="@${build_date}" "${root}/.MTREE"
    # pacman reads the metadata from the front of the archive.
    tar -C "${root}" --sort=name --owner=root:0 --group=root:0 -cf - .PKGINFO .MTREE usr \
        | zstd -q -19 -T0 -f -o "${OUT_DIR}/${name}"
    write_checksum "${name}"
}

# Downloads a pinned file once and refuses one with another checksum.
fetch_pinned() {
    local url="$1" sha256="$2" file="$3"
    if [ ! -f "${file}" ] || ! echo "${sha256}  ${file}" | sha256sum --check --status; then
        curl --fail --silent --show-error --location --retry 3 --output "${file}" "${url}"
        echo "${sha256}  ${file}" | sha256sum --check --status || {
            echo "Checksum mismatch for ${url}" >&2
            rm -f "${file}"
            exit 1
        }
    fi
}

fetch_tool() {
    fetch_pinned "$@"
    chmod +x "$3"
}

build_appimage() {
    local name="CresoEdit-${APP_VERSION}-${ARCH}.AppImage"
    local appdir="${STAGE_DIR}/CresoEdit.AppDir"
    local tool="${TOOLS_DIR}/appimagetool-${APPIMAGETOOL_VERSION}-${ARCH}.AppImage"
    local runtime="${TOOLS_DIR}/runtime-${APPIMAGE_RUNTIME_VERSION}-${ARCH}"
    local runtime_license="${TOOLS_DIR}/runtime-${APPIMAGE_RUNTIME_VERSION}-LICENSE.txt"
    echo "==> Packing ${name}..."
    fetch_tool "https://github.com/AppImage/appimagetool/releases/download/${APPIMAGETOOL_VERSION}/appimagetool-${ARCH}.AppImage" \
        "${APPIMAGETOOL_SHA256[${ARCH}]}" "${tool}"
    fetch_tool "https://github.com/AppImage/type2-runtime/releases/download/${APPIMAGE_RUNTIME_VERSION}/runtime-${ARCH}" \
        "${APPIMAGE_RUNTIME_SHA256[${ARCH}]}" "${runtime}"
    fetch_pinned "https://raw.githubusercontent.com/AppImage/type2-runtime/${APPIMAGE_RUNTIME_VERSION}/LICENSE" \
        "${APPIMAGE_RUNTIME_LICENSE_SHA256}" "${runtime_license}"

    assemble_prefix "${appdir}/usr" "appimage" yes
    # The runtime in front of the image is a program of its own, with its own license.
    install -m 644 "${runtime_license}" \
        "${appdir}/usr/share/doc/${BIN_NAME}/Third-Party-Notices/AppImage-runtime.txt"
    ln -s "usr/bin/${BIN_NAME}" "${appdir}/AppRun"
    # AppImage managers (AppManager, Gear Lever, …) read these keys to name the app and find
    # newer releases.
    local desktop="${appdir}/usr/share/applications/${BIN_NAME}.desktop"
    cat >>"${desktop}" <<EOF
X-AppImage-Name=CresoEdit
X-AppImage-Version=${APP_VERSION}
X-AppImage-Arch=${ARCH}
X-AppImage-Homepage=https://github.com/${GITHUB_OWNER}/${GITHUB_REPO}
X-AppImage-UpdateURL=https://github.com/${GITHUB_OWNER}/${GITHUB_REPO}
EOF
    install -m 644 "${desktop}" "${appdir}/${BIN_NAME}.desktop"
    install -m 644 "${ICONS_DIR}/256x256/apps/${BIN_NAME}.png" "${appdir}/${BIN_NAME}.png"
    ln -s "${BIN_NAME}.png" "${appdir}/.DirIcon"

    rm -f "${OUT_DIR}/${name}" "${OUT_DIR}/${name}.zsync"
    # The update information lets AppImageUpdate find the newest release's .zsync file and
    # download only the changed blocks. appimagetool writes NAME.zsync next to the image.
    local update_info="gh-releases-zsync|${GITHUB_OWNER}|${GITHUB_REPO}|latest|CresoEdit-*-${ARCH}.AppImage.zsync"
    # --appimage-extract-and-run: the tool is an AppImage itself and build machines have no FUSE.
    # Run in OUT_DIR: appimagetool writes the .zsync file into the working directory.
    (cd "${OUT_DIR}" && ARCH="${ARCH}" "${tool}" --appimage-extract-and-run --no-appstream \
        --runtime-file "${runtime}" --updateinformation "${update_info}" \
        "${appdir}" "${OUT_DIR}/${name}") >"${WORK_DIR}/appimagetool.log" 2>&1 || {
        cat "${WORK_DIR}/appimagetool.log" >&2
        exit 1
    }
    if [ ! -s "${OUT_DIR}/${name}.zsync" ]; then
        cat "${WORK_DIR}/appimagetool.log" >&2
        echo "appimagetool wrote no ${name}.zsync." >&2
        exit 1
    fi
    chmod 755 "${OUT_DIR}/${name}"
    write_checksum "${name}"
    echo "    ${OUT_DIR}/${name}.zsync"
}

GLIBC_VERSION="$(getconf GNU_LIBC_VERSION | awk '{ print $2 }')"

if wants tar.gz; then build_tarball; fi
if wants deb; then build_deb; fi
if wants pacman; then build_pacman; fi
if wants appimage; then build_appimage; fi

rm -rf "${STAGE_DIR}"
echo "Done. Packages for CresoEdit ${APP_VERSION} (${ARCH}) are in ${OUT_DIR}."
