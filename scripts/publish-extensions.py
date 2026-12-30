#!/usr/bin/env python3
"""Publish prepared extension ZIPs and update the signed CresoEdit catalog."""

import argparse
import base64
import hashlib
import json
from pathlib import Path
import re
import runpy
import shutil
import subprocess
import tempfile


# Keep in sync with `GITHUB_OWNER` in crates/creso-extensions/src/addons/catalog.rs.
GITHUB_OWNER = "cresohq"
REGISTRY = f"{GITHUB_OWNER}/cresoedit-addons"
CATALOG = f"repos/{REGISTRY}/contents/catalog-v2.json"
SIGNER = Path(__file__).with_name("sign-addon-catalog.py")
SUBMISSIONS = Path(__file__).with_name("extension-submission.py")
LICENSE = Path(__file__).resolve().parent.parent / "LICENSE"


FIRST_PARTY_PLATFORMS = {"macos-aarch64", "linux-x86_64", "linux-aarch64", "windows-x86_64"}


def gh(*args, input_data=None, missing_ok=False):
    result = subprocess.run(["gh", *args], input=input_data, capture_output=True)
    if result.returncode:
        error = result.stderr.decode(errors="replace")
        if missing_ok and re.search(r"\(HTTP 404\)", error):
            return None
        raise RuntimeError(error.strip() or "GitHub CLI failed")
    return result.stdout


def read_entry(path):
    entry = json.loads(path.read_text(encoding="utf-8"))
    ident = entry["manifest"]["id"]
    version = entry["manifest"]["version"]
    platform = entry["manifest"].get("platform")
    if not re.fullmatch(r"[a-z0-9-]+(?:\.[a-z0-9-]+)+", ident):
        raise ValueError(f"Invalid extension ID: {ident}")
    if not re.fullmatch(r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z.-]+)?", version):
        raise ValueError(f"Invalid extension version: {version}")
    if platform is not None and not re.fullmatch(r"[a-z0-9-]+-[a-z0-9_]+", platform):
        raise ValueError(f"Invalid extension platform: {platform}")
    archive = path.with_suffix(".zip")
    expected = f"{ident}-{version}" + (f"-{platform}" if platform else "") + ".zip"
    if archive.name != expected:
        raise ValueError(f"Unexpected ZIP filename: {archive.name}")
    if hashlib.sha256(archive.read_bytes()).hexdigest() != entry["sha256"]:
        raise ValueError(f"ZIP hash mismatch: {archive}")
    # License notices that must ship with the package (PDF Viewer: PDFium's notices).
    notices = archive.with_name(f"{archive.stem}-NOTICES.txt")
    return Package(entry, archive, notices if notices.is_file() else None)


class Package:
    def __init__(self, entry, archive, notices):
        manifest = entry["manifest"]
        self.entry = entry
        self.archive = archive
        self.notices = notices
        # A community extension is published with its author's license instead (`attach_source`).
        self.license = LICENSE
        self.stem = f"{manifest['id']}-{manifest['version']}"
        # The app downloads from this tag (`catalog.rs`); the `v` belongs to the tag only.
        self.tag = f"addon-{manifest['id']}-v{manifest['version']}"
        self.native = "platform" in manifest

    def extra_assets(self, temp):
        """Files published next to the package: license notices and, for native builds,
        CresoEdit's own license, shared by all platform packages of the release."""
        assets = []
        if self.notices:
            assets.append(copy_as(self.notices, temp / f"{self.stem}-NOTICES.txt"))
        if self.native:
            assets.append(copy_as(self.license, temp / f"{self.stem}-LICENSE.txt"))
        return assets


def copy_as(source, target):
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)
    return target


def upload_package(tag, archive, temp):
    existing = gh("api", f"repos/{REGISTRY}/releases/tags/{tag}", missing_ok=True)
    if not existing:
        gh("release", "create", tag, str(archive), "--repo", REGISTRY,
           "--latest=false", "--title", tag, "--notes", "CresoEdit extension package.")
        return
    release = json.loads(existing)
    asset = next((asset for asset in release["assets"] if asset["name"] == archive.name), None)
    if asset is None:
        gh("release", "upload", tag, str(archive), "--repo", REGISTRY)
        return
    expected = f"sha256:{hashlib.sha256(archive.read_bytes()).hexdigest()}"
    if asset.get("digest") is None:
        download = temp / "download"
        gh("release", "download", tag, "--repo", REGISTRY,
           "--pattern", archive.name, "--dir", str(download))
        downloaded = download / archive.name
        actual = f"sha256:{hashlib.sha256(downloaded.read_bytes()).hexdigest()}"
        downloaded.unlink()
    else:
        actual = asset["digest"]
    if actual != expected:
        raise ValueError(f"Published ZIP differs for {tag}")


def attach_source(releases, submission_path, source_root):
    """Checks packages built from a submission against its pinned source and records
    the source in their catalog entries and its license on their releases."""
    submissions = runpy.run_path(str(SUBMISSIONS))
    submission = submissions["load_submission"](submission_path)
    manifest = submissions["validate_source"](submission, source_root)
    license_file = submissions["license_file"](submission, source_root)
    for package in releases:
        submissions["check_built"](submission, manifest, package.entry)
        # The catalog names no source for CresoEdit's own extensions: older versions refuse it.
        if not submissions["is_first_party"](submission["id"]):
            package.entry["source"] = submissions["source_of"](submission)
        package.license = license_file


def check_first_party(releases, catalog):
    """One of CresoEdit's own extensions is published once per version, for every platform.

    The catalog does not say which commit its packages came from, so nothing is added to a version
    later: raise the version instead.
    """
    signer = runpy.run_path(str(SIGNER))
    ident = releases[0].entry["manifest"]["id"]
    if not ident.startswith(signer["RESERVED_PREFIX"]):
        return
    version = releases[0].entry["manifest"]["version"]
    platforms = {package.entry["manifest"].get("platform") for package in releases}
    if platforms != FIRST_PARTY_PLATFORMS:
        missing = ", ".join(sorted(FIRST_PARTY_PLATFORMS - platforms)) or "none"
        raise ValueError(f"{ident}: needs a package for every platform (missing: {missing})")
    for published in signer["catalog_entries"](catalog):
        if (published["manifest"]["id"] == ident
                and signer["version_key"](published["manifest"]["version"]) >= signer["version_key"](version)):
            raise ValueError(
                f"{ident}: version {version} must be higher than the published "
                f"{published['manifest']['version']}"
            )


def write_entries(releases, temp):
    """The release entries as files for the signer, including any recorded source."""
    paths = []
    for index, package in enumerate(releases):
        path = temp / "entries" / f"{index}.json"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(package.entry), encoding="utf-8")
        paths.append(path)
    return paths


def publish(directory, key, public_key, submission=None, source=None, allow_source_change=False):
    found = sorted(path for path in directory.glob("*.json") if path.with_suffix(".zip").is_file())
    if not found:
        raise ValueError("Expected at least one ZIP and its JSON release entry")
    releases = [read_entry(entry) for entry in found]
    if submission:
        attach_source(releases, submission, source)
    with tempfile.TemporaryDirectory() as directory:
        temp = Path(directory)
        entries = write_entries(releases, temp)
        metadata = gh("api", f"{CATALOG}?ref=addon-catalog", missing_ok=True)
        catalog = temp / "catalog.json"
        command = ["python3", str(SIGNER), str(entries[0]), str(catalog),
                   "--key", str(key), "--public-key", public_key]
        for entry in entries[1:]:
            command.extend(["--additional", str(entry)])
        if allow_source_change:
            command.append("--allow-source-change")
        request = {"branch": "addon-catalog", "message": "Publish extension catalog"}
        if metadata:
            previous_catalog = temp / "previous.json"
            previous_catalog.write_bytes(base64.b64decode(json.loads(metadata)["content"]))
            if submission:
                envelope = json.loads(previous_catalog.read_text(encoding="utf-8"))
                check_first_party(releases, json.loads(envelope["payload"]))
            command.extend(["--previous", str(previous_catalog)])
            request["sha"] = json.loads(metadata)["sha"]
        subprocess.run(command, check=True)

        signer = runpy.run_path(str(SIGNER))
        published = json.loads(json.loads(catalog.read_text(encoding="utf-8"))["payload"])
        uploaded = set()
        for index, package in enumerate(releases):
            # The entry's own package keeps `<id>-<version>.zip` for older app versions; other
            # platform packages are uploaded as `<id>-<version>-<platform>.zip`.
            name = signer["asset_name"](published, package.entry)
            archive = copy_as(package.archive, temp / "assets" / str(index) / name)
            upload_package(package.tag, archive, temp)
            # Notices and the license are shared by all platform packages of a release.
            for asset in package.extra_assets(temp / "extra" / str(index)):
                if (package.tag, asset.name) not in uploaded:
                    uploaded.add((package.tag, asset.name))
                    gh("release", "upload", package.tag, str(asset), "--repo", REGISTRY, "--clobber")
            print(package.tag, archive.name, flush=True)

        request["content"] = base64.b64encode(catalog.read_bytes()).decode("ascii")
        gh("api", "--method", "PUT", CATALOG, "--input", "-",
           input_data=json.dumps(request).encode("utf-8"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--key", type=Path, required=True)
    parser.add_argument("--public-key", required=True)
    parser.add_argument("--submission", type=Path, help="submissions/<id>.toml of the extension")
    parser.add_argument("--source", type=Path, help="checkout of the submission's pinned commit")
    parser.add_argument(
        "--allow-source-change", action="store_true",
        help="maintainer override: publish a third-party ID from another source repository",
    )
    args = parser.parse_args()
    if bool(args.submission) != bool(args.source):
        parser.error("--submission and --source go together")
    publish(args.directory, args.key, args.public_key, args.submission, args.source, args.allow_source_change)


if __name__ == "__main__":
    main()
