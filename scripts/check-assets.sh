#!/usr/bin/env bash
# Embedded asset size and PNG dimension guard for RustEmbed directories.
# Keeps binary size and GPU texture RAM lean by preventing accidental high-res
# branding dumps inside embedded crate asset directories.
set -euo pipefail

cd "$(dirname "$0")/.."

python3 - <<'PY'
import os
import struct
import sys

# (directory, max_total_bytes, max_file_bytes, check_png_dimensions)
BUDGETS = [
    ("crates/creso-ui/assets", 3 * 1024 * 1024, 512 * 1024, True),
    ("crates/creso-remote/web", 1 * 1024 * 1024, 512 * 1024, False),
]
MAX_PNG_DIM = 512

errors = []

for root, max_total, max_file, check_png in BUDGETS:
    if not os.path.isdir(root):
        errors.append(f"Missing embedded asset directory: {root}")
        continue

    total = 0
    for dirpath, _, filenames in os.walk(root):
        for name in sorted(filenames):
            path = os.path.join(dirpath, name)
            size = os.path.getsize(path)
            total += size
            if size > max_file:
                errors.append(
                    f"{path} is {size // 1024} KiB (limit {max_file // 1024} KiB). "
                    "Keep high-res branding originals under assets/branding/."
                )
            if check_png and name.lower().endswith(".png"):
                with open(path, "rb") as f:
                    header = f.read(24)
                if len(header) >= 24 and header[:8] == b"\x89PNG\r\n\x1a\n" and header[12:16] == b"IHDR":
                    width, height = struct.unpack(">II", header[16:24])
                    if width > MAX_PNG_DIM or height > MAX_PNG_DIM:
                        errors.append(
                            f"{path} is {width}x{height} px (limit {MAX_PNG_DIM}x{MAX_PNG_DIM} px). "
                            "Downscale embedded UI PNGs and store originals in assets/branding/."
                        )

    if total > max_total:
        errors.append(
            f"{root} total size is {total / (1024 * 1024):.2f} MiB "
            f"(limit {max_total / (1024 * 1024):.2f} MiB)."
        )

if errors:
    for err in errors:
        print(f"ERROR: {err}", file=sys.stderr)
    sys.exit(1)

print("Embedded asset budget guard passed.")
PY
