#!/usr/bin/env bash
# Renders the app icons from their originals.
#
#   ./scripts/app-icons.sh [source-dir]
#
# The source folder (default: assets/branding/app-icons/) holds square PNGs:
#
#   <theme-id>.png  icon of that theme (for example creso-espresso.png), picked automatically
#                   when the user lets the app icon follow the theme
#   legacy.png      the previous </> icon
#
# Writes a 256 px WebP per PNG to crates/creso-ui/assets/app-icons/ (what the settings, the
# welcome screen, and the macOS Dock show), replacing only the icons found in the source folder.
# When the source folder has creso-sand.png (the default icon), it is also copied to
# assets/branding/app-icons/ for the Linux packages and turned into the macOS bundle icon.
# The repository keeps only the originals the build needs (creso-sand.png and legacy.png); the
# other themes' originals live outside it. Originals: at least 1024 px, transparent margin.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BRANDING_DIR="${ROOT_DIR}/assets/branding/app-icons"
SRC_DIR="${1:-${BRANDING_DIR}}"
OUT_DIR="${ROOT_DIR}/crates/creso-ui/assets/app-icons"
ICNS="${ROOT_DIR}/crates/creso-app/assets/CresoEdit.icns"
DEFAULT_ICON="creso-sand"

if command -v magick >/dev/null 2>&1; then
    IMAGEMAGICK=(magick)
else
    echo "Missing tool: ImageMagick 7 (magick)" >&2
    exit 1
fi

mkdir -p "${OUT_DIR}"
shopt -s nullglob
for src in "${SRC_DIR}"/*.png; do
    id="$(basename "${src}" .png)"
    "${IMAGEMAGICK[@]}" "${src}" -filter Lanczos -resize 256x256 -strip \
        -quality 92 -define webp:alpha-quality=100 "${OUT_DIR}/${id}.webp"
    echo "app icon: ${id}"
done

if [[ ! -f "${SRC_DIR}/${DEFAULT_ICON}.png" ]]; then
    echo "No ${DEFAULT_ICON}.png in ${SRC_DIR}: bundle icon left as it is"
    exit 0
fi
if [[ "$(cd "${SRC_DIR}" && pwd)" != "${BRANDING_DIR}" ]]; then
    cp "${SRC_DIR}/${DEFAULT_ICON}.png" "${BRANDING_DIR}/${DEFAULT_ICON}.png"
fi

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "${WORK_DIR}"' EXIT
for size in 16 32 64 128 256 512 1024; do
    "${IMAGEMAGICK[@]}" "${SRC_DIR}/${DEFAULT_ICON}.png" -filter Lanczos -resize "${size}x${size}" \
        -strip -define png:compression-level=9 "${WORK_DIR}/${size}.png"
done
# PNG chunks by type: 16, 32, 16@2x, 32@2x, 128, 256, 128@2x, 512, 256@2x, 512@2x.
python3 -I - "${WORK_DIR}" "${ICNS}" <<'PY'
import struct, sys

work, out = sys.argv[1], sys.argv[2]
chunks = [("icp4", 16), ("icp5", 32), ("ic11", 32), ("ic12", 64), ("ic07", 128),
          ("ic08", 256), ("ic13", 256), ("ic09", 512), ("ic14", 512), ("ic10", 1024)]
body = b""
for kind, size in chunks:
    with open(f"{work}/{size}.png", "rb") as png:
        data = png.read()
    body += kind.encode() + struct.pack(">I", len(data) + 8) + data
with open(out, "wb") as icns:
    icns.write(b"icns" + struct.pack(">I", len(body) + 8) + body)
PY
echo "bundle icon: ${ICNS}"
