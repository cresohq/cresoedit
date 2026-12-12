#!/usr/bin/env bash
# Renders the app icons from their originals in assets/branding/app-icons/.
#
#   <theme-id>.png  icon of that theme (for example creso-espresso.png), picked automatically
#                   when the user lets the app icon follow the theme
#   legacy.png      the previous </> icon
#
# Writes 256 px WebP files to crates/creso-ui/assets/app-icons/ (what the settings, the welcome
# screen, and the macOS Dock show) and rebuilds the macOS bundle icon from creso-sand.png, the
# default icon. Originals should be square PNGs of at least 1024 px with a transparent margin.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC_DIR="${ROOT_DIR}/assets/branding/app-icons"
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
find "${OUT_DIR}" -maxdepth 1 -name '*.webp' -delete
shopt -s nullglob
for src in "${SRC_DIR}"/*.png; do
    id="$(basename "${src}" .png)"
    "${IMAGEMAGICK[@]}" "${src}" -filter Lanczos -resize 256x256 -strip \
        -quality 92 -define webp:alpha-quality=100 "${OUT_DIR}/${id}.webp"
    echo "app icon: ${id}"
done

if [[ ! -f "${SRC_DIR}/${DEFAULT_ICON}.png" ]]; then
    echo "Missing default icon ${SRC_DIR}/${DEFAULT_ICON}.png" >&2
    exit 1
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
