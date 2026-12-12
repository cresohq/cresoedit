#!/usr/bin/env python3
"""Fills the AUR template `packaging/aur/PKGBUILD` for one release. Run with python3 -I.

    python3 -I scripts/aur-pkgbuild.py X.Y.Z dist/linux-release --out <aur-clone>/PKGBUILD

The template carries placeholders instead of a version and checksums, so it never describes an
old release as if it were current. This script replaces them with the version and the SHA-256
sums from the release's `cresoedit-X.Y.Z-linux-<arch>.tar.gz.sha256` files, which it looks for
anywhere below the given folder (`gh run download` puts each architecture in its own folder).
Without `--out` the filled PKGBUILD goes to standard output.
"""

import argparse
import re
import sys
from pathlib import Path


TEMPLATE = Path(__file__).resolve().parent.parent / "packaging" / "aur" / "PKGBUILD"
ARCHES = ("x86_64", "aarch64")
VERSION_RE = re.compile(r"^[0-9]+\.[0-9]+\.[0-9]+$")
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")


class FillError(Exception):
    """A missing or malformed input; the message says which."""


def checksum_placeholder(arch):
    return f"@SHA256_{arch.upper()}@"


def tarball_name(version, arch):
    return f"cresoedit-{version}-linux-{arch}.tar.gz"


def read_sha256(folder, version, arch):
    """Returns the checksum from the release's `.sha256` file for `arch`."""
    name = tarball_name(version, arch)
    found = sorted(folder.rglob(f"{name}.sha256"))
    if len(found) != 1:
        raise FillError(f"expected one {name}.sha256 below {folder}, found {len(found)}")
    fields = found[0].read_text(encoding="utf-8").split()
    if len(fields) != 2 or fields[1].lstrip("*") != name:
        raise FillError(f"{found[0]} is not a sha256sum line for {name}")
    digest = fields[0].lower()
    if not SHA256_RE.match(digest):
        raise FillError(f"{found[0]} does not hold a SHA-256 sum")
    return digest


def fill(template, version, sums):
    """Replaces every placeholder exactly once; fails if the template no longer has one."""
    if not VERSION_RE.match(version):
        raise FillError(f"version must look like X.Y.Z, got {version!r}")
    values = {"@VERSION@": version}
    for arch in ARCHES:
        values[checksum_placeholder(arch)] = sums[arch]
    for placeholder, value in values.items():
        if template.count(placeholder) != 1:
            raise FillError(f"the template must contain {placeholder} exactly once")
        template = template.replace(placeholder, value)
    leftover = re.search(r"@[A-Z0-9_]+@", template)
    if leftover:
        raise FillError(f"unknown placeholder {leftover.group(0)} in the template")
    return template


def main(argv):
    parser = argparse.ArgumentParser(description="Fill the AUR PKGBUILD template for a release.")
    parser.add_argument("version", help="release version without the leading v, e.g. 2.7.0")
    parser.add_argument("sha256_dir", type=Path, help="folder with the release's .sha256 files")
    parser.add_argument("--out", type=Path, help="where to write the PKGBUILD (default: stdout)")
    args = parser.parse_args(argv)
    try:
        sums = {arch: read_sha256(args.sha256_dir, args.version, arch) for arch in ARCHES}
        result = fill(TEMPLATE.read_text(encoding="utf-8"), args.version, sums)
    except (FillError, OSError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    if args.out:
        args.out.write_text(result, encoding="utf-8")
    else:
        sys.stdout.write(result)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
