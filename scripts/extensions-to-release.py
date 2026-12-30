#!/usr/bin/env python3
"""Compare our extensions with the catalog that CresoEdit reads (Python 3.11+, needs Git and the network).

    extensions-to-release.py                       list the versions that wait to be published
    extensions-to-release.py --require-published   the same, and fail while there are any
    extensions-to-release.py --download <folder>   get the published packages for this computer

The source is `main` of cresohq/cresoedit-extensions. Its own check asks for a new version whenever an
extension changed, so comparing versions is enough here.
"""

import argparse
import json
from pathlib import Path
import platform
import runpy
import subprocess
import sys
import tempfile
import tomllib

BUNDLED = runpy.run_path(str(Path(__file__).with_name("bundled-color-picker.py")))
SIGNER = BUNDLED["SIGNER"]
version_key = SIGNER["version_key"]
REPOSITORY = runpy.run_path(str(Path(__file__).with_name("extension-submission.py")))["FIRST_PARTY_REPOSITORY"]
GUIDE = 'docs/releasing.md, "Publish extensions before each app release"'


def source_versions(root):
    """ID and version of every extension in a checkout of the extensions repository."""
    versions = {}
    for path in sorted(root.glob("extensions/*/extension.toml")):
        manifest = tomllib.loads(path.read_text(encoding="utf-8"))
        versions[manifest["id"]] = manifest["version"]
    if not versions:
        raise ValueError(f"No extensions in {root}")
    return versions


def newest_entries(catalog, ids):
    """The catalog entry with the highest version of each of `ids` that is published."""
    newest = {}
    for entry in SIGNER["catalog_entries"](catalog):
        manifest = entry["manifest"]
        known = newest.get(manifest["id"])
        if manifest["id"] in ids and (
            known is None or version_key(manifest["version"]) > version_key(known["manifest"]["version"])
        ):
            newest[manifest["id"]] = entry
    return newest


def pending(versions, catalog):
    """One line for every extension whose source is ahead of the catalog."""
    published = newest_entries(catalog, versions)
    lines = []
    for ident, version in versions.items():
        old = published[ident]["manifest"]["version"] if ident in published else None
        if old is None or version_key(version) > version_key(old):
            lines.append(f"{ident}: {old or 'unpublished'} → {version}")
    return lines


def report(lines, require_published):
    if not lines or not require_published:
        print("".join(f"{line}\n" for line in lines), end="")
        return 0
    print("Publish these extensions before the app release:", file=sys.stderr)
    for line in lines:
        print(f"  {line}", file=sys.stderr)
    print(f"See {GUIDE}.", file=sys.stderr)
    return 1


def package(entry, target):
    """Version and checksum of the package of a catalog entry for `target`."""
    manifest = entry["manifest"]
    if manifest["platform"] == target:
        return manifest["version"], entry["sha256"]
    if target not in entry.get("packages", {}):
        raise ValueError(f"{manifest['id']} {manifest['version']} is not published for {target}")
    return manifest["version"], entry["packages"][target]["sha256"]


def download(entries, target, folder, fetch=BUNDLED["download"]):
    """Writes `<id>.zip` for every entry, after comparing it with the catalog."""
    folder.mkdir(parents=True, exist_ok=True)
    for ident, entry in entries.items():
        version, checksum = package(entry, target)
        data = fetch(BUNDLED["asset_url"](version, target, ident))
        if BUNDLED["sha256"](data) != checksum:
            raise ValueError(f"The package of {ident} {version} differs from the catalog")
        (folder / f"{ident}.zip").write_bytes(data)


def this_platform():
    system = {"darwin": "macos", "win32": "windows"}.get(sys.platform, sys.platform)
    machine = {"arm64": "aarch64", "amd64": "x86_64"}.get(platform.machine().lower(), platform.machine().lower())
    return f"{system}-{machine}"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--require-published", action="store_true",
                      help="fail while an extension still has to be published")
    mode.add_argument("--download", type=Path, metavar="FOLDER")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        subprocess.run(["git", "clone", "--quiet", "--depth", "1", REPOSITORY, directory], check=True)
        versions = source_versions(Path(directory))
    # Users get the signature checked by CresoEdit. Here it only decides what still waits, and the
    # OpenSSL of macOS could not check it.
    catalog = json.loads(json.loads(BUNDLED["download"](BUNDLED["CATALOG"]))["payload"])
    if args.download:
        download(newest_entries(catalog, versions), this_platform(), args.download)
        return 0
    return report(pending(versions, catalog), args.require_published)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, subprocess.CalledProcessError, BUNDLED["BundleError"]) as error:
        print(f"error: {error}", file=sys.stderr)
        sys.exit(2)
