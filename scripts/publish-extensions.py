#!/usr/bin/env python3
"""Publish prepared extension ZIPs and update the signed CresoEdit catalog."""

import argparse
import base64
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile


# Keep in sync with `GITHUB_OWNER` in crates/creso-extensions/src/addons/catalog.rs.
GITHUB_OWNER = "cresohq"
REGISTRY = f"{GITHUB_OWNER}/cresoedit-addons"
CATALOG = f"repos/{REGISTRY}/contents/catalog-v2.json"
SIGNER = Path(__file__).with_name("sign-addon-catalog.py")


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
    if not re.fullmatch(r"[a-z0-9-]+(?:\.[a-z0-9-]+)+", ident):
        raise ValueError(f"Invalid extension ID: {ident}")
    if not re.fullmatch(r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z.-]+)?", version):
        raise ValueError(f"Invalid extension version: {version}")
    archive = path.with_suffix(".zip")
    if archive.name != f"{ident}-{version}.zip":
        raise ValueError(f"Unexpected ZIP filename: {archive.name}")
    if hashlib.sha256(archive.read_bytes()).hexdigest() != entry["sha256"]:
        raise ValueError(f"ZIP hash mismatch: {archive}")
    # License notices that must ship with the package (PDF Viewer: PDFium's notices).
    notices = archive.with_name(f"{ident}-{version}-NOTICES.txt")
    return f"addon-{ident}-v{version}", archive, notices if notices.is_file() else None


def publish(directory, key, public_key):
    entries = sorted(path for path in directory.glob("*.json") if path.with_suffix(".zip").is_file())
    if not entries:
        raise ValueError("Expected at least one ZIP and its JSON release entry")
    releases = [read_entry(entry) for entry in entries]
    with tempfile.TemporaryDirectory() as directory:
        temp = Path(directory)
        metadata = gh("api", f"{CATALOG}?ref=addon-catalog", missing_ok=True)
        catalog = temp / "catalog.json"
        command = ["python3", str(SIGNER), str(entries[0]), str(catalog),
                   "--key", str(key), "--public-key", public_key]
        for entry in entries[1:]:
            command.extend(["--additional", str(entry)])
        request = {"branch": "addon-catalog", "message": "Publish extension catalog"}
        if metadata:
            previous_catalog = temp / "previous.json"
            previous_catalog.write_bytes(base64.b64decode(json.loads(metadata)["content"]))
            command.extend(["--previous", str(previous_catalog)])
            request["sha"] = json.loads(metadata)["sha"]
        subprocess.run(command, check=True)

        for tag, archive, notices in releases:
            existing = gh("api", f"repos/{REGISTRY}/releases/tags/{tag}", missing_ok=True)
            if existing:
                release = json.loads(existing)
                asset = next((asset for asset in release["assets"] if asset["name"] == archive.name), None)
                if asset is None:
                    gh("release", "upload", tag, str(archive), "--repo", REGISTRY)
                else:
                    expected = f"sha256:{hashlib.sha256(archive.read_bytes()).hexdigest()}"
                    if asset.get("digest") is None:
                        gh("release", "download", tag, "--repo", REGISTRY,
                           "--pattern", archive.name, "--dir", str(temp))
                        downloaded = temp / archive.name
                        actual = f"sha256:{hashlib.sha256(downloaded.read_bytes()).hexdigest()}"
                        downloaded.unlink()
                    else:
                        actual = asset["digest"]
                    if actual != expected:
                        raise ValueError(f"Published ZIP differs for {tag}")
            else:
                gh("release", "create", tag, str(archive), "--repo", REGISTRY,
                   "--latest=false", "--title", tag, "--notes", "CresoEdit extension package.")
            if notices:
                gh("release", "upload", tag, str(notices), "--repo", REGISTRY, "--clobber")
            print(tag, flush=True)

        request["content"] = base64.b64encode(catalog.read_bytes()).decode("ascii")
        gh("api", "--method", "PUT", CATALOG, "--input", "-",
           input_data=json.dumps(request).encode("utf-8"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--key", type=Path, required=True)
    parser.add_argument("--public-key", required=True)
    args = parser.parse_args()
    publish(args.directory, args.key, args.public_key)


if __name__ == "__main__":
    main()
