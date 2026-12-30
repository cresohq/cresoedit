#!/usr/bin/env python3
"""The published Color Picker that the app packages ship (Python 3.11+).

    bundled-color-picker.py <platform> <output.zip>   download it, or take it from the cache
    bundled-color-picker.py --update                  pin the newest published version

`crates/creso-extensions/bundled/packages.toml` pins the version and the SHA-256 per platform. A
package that is missing, differs, or has another manifest than the one compiled into the app stops
the build. Nothing is built here: the package is the one users get from the catalog.
"""

import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess
import sys
import tempfile
import tomllib
import urllib.error
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parent.parent
BUNDLED = ROOT / "crates/creso-extensions/bundled"
# Keep in sync with `GITHUB_OWNER` in crates/creso-extensions/src/addons/catalog.rs.
ADDONS = "cresohq/cresoedit-addons"
CATALOG = f"https://raw.githubusercontent.com/{ADDONS}/addon-catalog/catalog-v2.json"
ID = "creso.color-picker"
# The platforms whose app packages ship it.
PLATFORMS = ("macos-aarch64", "windows-x86_64")
SIGNER = runpy.run_path(str(Path(__file__).with_name("sign-addon-catalog.py")))


class BundleError(Exception):
    """The app cannot be packaged with this Color Picker."""


def read_pin(bundled=BUNDLED):
    pin = tomllib.loads((bundled / "packages.toml").read_text(encoding="utf-8"))
    SIGNER["version_key"](pin["version"])
    for platform in PLATFORMS:
        if not re.fullmatch(r"[0-9a-f]{64}", pin["sha256"].get(platform, "")):
            raise BundleError(f"packages.toml has no SHA-256 for {platform}")
    return pin


def asset_url(version, platform, ident=ID):
    """The macOS package is the entry's own one, whose name has no platform."""
    suffix = "" if platform == SIGNER["PRIMARY_PLATFORM"] else f"-{platform}"
    return f"https://github.com/{ADDONS}/releases/download/addon-{ident}-v{version}/{ident}-{version}{suffix}.zip"


def download(url):
    try:
        with urllib.request.urlopen(url, timeout=60) as response:
            return response.read()
    except (urllib.error.URLError, TimeoutError) as error:
        raise BundleError(f"Cannot download {url}: {error}") from error


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def check_package(path, platform, pin, bundled=BUNDLED):
    """The manifest inside must be the one compiled into the app, for this platform."""
    with zipfile.ZipFile(path) as package:
        if sorted(package.namelist()) != ["extension.toml", "plugin"]:
            raise BundleError(f"{path.name} does not hold exactly extension.toml and plugin")
        manifest = tomllib.loads(package.read("extension.toml").decode("utf-8"))
    expected = tomllib.loads((bundled / "color-picker.toml").read_text(encoding="utf-8"))
    if manifest != {**expected, "platform": platform} or manifest["version"] != pin["version"]:
        raise BundleError("bundled/color-picker.toml differs from the manifest of the pinned package")


def fetch(platform, output, cache, bundled=BUNDLED, download=download):
    pin = read_pin(bundled)
    if platform not in PLATFORMS:
        raise BundleError(f"No Color Picker is bundled for {platform}")
    expected = pin["sha256"][platform]
    cached = cache / f"{ID}-{expected}.zip"
    if not cached.is_file() or sha256(cached.read_bytes()) != expected:
        url = asset_url(pin["version"], platform)
        data = download(url)
        if sha256(data) != expected:
            raise BundleError(f"{url} has SHA-256 {sha256(data)}, expected {expected}")
        cache.mkdir(parents=True, exist_ok=True)
        # Renamed when complete, so an interrupted build leaves no half package behind.
        part = cache / f"{cached.name}.{os.getpid()}.part"
        part.write_bytes(data)
        part.replace(cached)
    check_package(cached, platform, pin, bundled)
    output.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(cached, output)


def verified_catalog(data, public_key):
    """The payload of the signed catalog, after its signature was checked with openssl."""
    envelope = json.loads(data)
    with tempfile.TemporaryDirectory() as directory:
        temp = Path(directory)
        (temp / "key.der").write_bytes(bytes.fromhex("302a300506032b6570032100") + bytes.fromhex(public_key))
        (temp / "payload").write_bytes(envelope["payload"].encode("utf-8"))
        (temp / "signature").write_bytes(bytes.fromhex(envelope["signature"]))
        result = subprocess.run(
            ["openssl", "pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER", "-inkey", temp / "key.der",
             "-in", temp / "payload", "-sigfile", temp / "signature"],
            capture_output=True,
        )
    if result.returncode:
        reason = result.stderr.decode(errors="replace").strip()
        raise BundleError(f"Cannot verify the catalog (this needs OpenSSL 3, not LibreSSL): {reason}")
    return json.loads(envelope["payload"])


def app_public_key():
    """The catalog key compiled into the app."""
    return (ROOT / "crates/creso-extensions/src/addons/catalog-key.txt").read_text(encoding="utf-8").strip()


def newest(catalog):
    """Version and checksums of the newest Color Picker in `catalog` (a payload)."""
    entries = [entry for entry in SIGNER["catalog_entries"](catalog) if entry["manifest"]["id"] == ID]
    entry = max(entries, key=lambda entry: SIGNER["version_key"](entry["manifest"]["version"]))
    version = entry["manifest"]["version"]
    sums = {entry["manifest"]["platform"]: entry["sha256"]}
    sums |= {platform: package["sha256"] for platform, package in entry.get("packages", {}).items()}
    missing = [platform for platform in PLATFORMS if platform not in sums]
    if missing:
        raise BundleError(f"Color Picker {version} is not published for {', '.join(missing)}")
    return version, sums


def update(catalog, bundled=BUNDLED, download=download):
    """Pins the newest version of `catalog`. Writes only after its package was checked."""
    version, sums = newest(catalog)
    platform = PLATFORMS[0]
    data = download(asset_url(version, platform))
    if sha256(data) != sums[platform]:
        raise BundleError("The published package differs from the catalog")
    with zipfile.ZipFile(io.BytesIO(data)) as package:
        manifest = package.read("extension.toml")
    path = bundled / "packages.toml"
    comment = "".join(line for line in path.read_text(encoding="utf-8").splitlines(True) if line.startswith("#"))
    lines = "".join(f'{platform} = "{sums[platform]}"\n' for platform in PLATFORMS)
    path.write_text(f'{comment}version = "{version}"\n\n[sha256]\n{lines}', encoding="utf-8")
    (bundled / "color-picker.toml").write_bytes(manifest)
    return version


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("platform", nargs="?", choices=PLATFORMS)
    parser.add_argument("output", nargs="?", type=Path)
    parser.add_argument("--cache", type=Path, default=ROOT / "target/bundled-addons")
    parser.add_argument("--update", action="store_true")
    args = parser.parse_args()
    if args.update:
        print("Color Picker", update(verified_catalog(download(CATALOG), app_public_key())))
    elif args.platform and args.output:
        fetch(args.platform, args.output, args.cache)
    else:
        parser.error("name a platform and an output file, or --update")


if __name__ == "__main__":
    try:
        main()
    except BundleError as error:
        print(f"ERROR: {error}", file=sys.stderr)
        sys.exit(1)
