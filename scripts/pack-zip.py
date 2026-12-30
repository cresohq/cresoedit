#!/usr/bin/env python3
"""Packs a folder as a .zip for Windows, with the same bytes for the same files.

    pack-zip.py PARENT FOLDER OUTPUT

Writes PARENT/FOLDER to OUTPUT, with FOLDER as the top folder. SOURCE_DATE_EPOCH sets the time of
all files.
"""

import os
import sys
import time
import zipfile


def pack(parent, folder, output):
    epoch = int(os.environ.get("SOURCE_DATE_EPOCH", time.time()))
    # A .zip knows no time before 1980.
    stamp = time.gmtime(max(epoch, 315532800))[:6]
    paths = []
    for directory, folders, files in os.walk(os.path.join(parent, folder)):
        folders.sort()
        paths.extend(os.path.join(directory, name) for name in sorted(files))
    with zipfile.ZipFile(output, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for path in paths:
            info = zipfile.ZipInfo(os.path.relpath(path, parent).replace(os.sep, "/"), stamp)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o644 << 16
            with open(path, "rb") as source:
                archive.writestr(info, source.read())


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    pack(*sys.argv[1:])
