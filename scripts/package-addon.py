#!/usr/bin/env python3
"""Build a CresoEdit ZIP and its catalog entry using Python 3.11+."""

import argparse
import hashlib
import json
import platform
import re
import tomllib
import zipfile
from pathlib import Path


def theme_files(manifest, folder):
    """The theme JSON files a `kind = "theme"` manifest lists, read from beside the manifest."""
    listed = manifest.get("themes", [])
    if not listed or len(listed) > 16:
        raise ValueError("A theme package lists 1 to 16 theme files")
    root = folder.resolve()
    files = {}
    for item in listed:
        name = item.get("file", "") if isinstance(item, dict) else ""
        if not re.fullmatch(r"[A-Za-z0-9_.-]+(?:/[A-Za-z0-9_.-]+)*\.json", name) or ".." in name.split("/"):
            raise ValueError(f"Invalid theme file path: {name!r}")
        path = (folder / name).resolve()
        if root not in path.parents or not path.is_file():
            raise ValueError(f"Theme file not found inside the package folder: {name}")
        files[name] = path.read_bytes()
    return files


def package(manifest_path, module_path, native_path, output):
    manifest_bytes = manifest_path.read_bytes()
    manifest = tomllib.loads(manifest_bytes.decode("utf-8"))
    addon_id = manifest["id"]
    version = manifest["version"]
    if not re.fullmatch(r"[a-z0-9-]+(?:\.[a-z0-9-]+)+", addon_id):
        raise ValueError("Expected a publisher-qualified add-on ID")
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:-[a-zA-Z0-9.-]+)?", version):
        raise ValueError("Expected a semantic version without build metadata")

    kind = manifest["kind"]
    if kind == "editor" and not (module_path and not native_path):
        raise ValueError("Editor packages require a Wasm module")
    if kind in {"color-picker", "document-provider", "image-tool", "paged-document", "extension"}:
        if not native_path or module_path:
            raise ValueError("Native extensions require a standalone executable")
        system = platform.system().lower()
        machine = platform.machine().lower()
        system = {"darwin": "macos"}.get(system, system)
        machine = {"arm64": "aarch64", "amd64": "x86_64"}.get(machine, machine)
        target = f"{system}-{machine}"
        manifest_text = manifest_bytes.decode("utf-8")
        manifest_text = re.sub(r'(?m)^platform\s*=.*$', f'platform = "{target}"', manifest_text)
        manifest_bytes = manifest_text.encode("utf-8")
        manifest = tomllib.loads(manifest_text)
        if manifest.get("platform") != target:
            raise ValueError("Native manifest must specify a platform field")
    elif kind == "theme":
        if module_path or native_path:
            raise ValueError("Theme packages hold only theme files")
    elif kind != "editor":
        raise ValueError(f"Unknown add-on kind: {kind}")

    output.mkdir(parents=True, exist_ok=True)
    # Native packages of one version are built per platform and published side by side
    # (scripts/publish-extensions.py), so their file names carry the target.
    stem = f"{addon_id}-{version}"
    if "platform" in manifest:
        stem = f"{stem}-{manifest['platform']}"
    archive = output / f"{stem}.zip"
    entry = output / f"{stem}.json"
    files = {"extension.toml": manifest_bytes}
    if module_path:
        files["plugin.wasm"] = module_path.read_bytes()
    if kind == "theme":
        files.update(theme_files(manifest, manifest_path.parent))
    if native_path:
        files["plugin"] = native_path.read_bytes()
        if kind == "extension" and not files["plugin"]:
            raise ValueError("Empty extension executable")
    with zipfile.ZipFile(archive, "w") as package_file:
        for name, data in files.items():
            # A fixed timestamp makes a repeated build of the same files identical.
            info = zipfile.ZipInfo(name)
            if name == "plugin":
                info.create_system = 3
                info.external_attr = 0o100755 << 16
            package_file.writestr(info, data, zipfile.ZIP_DEFLATED)
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    entry.write_text(
        json.dumps({"manifest": manifest, "sha256": digest}, indent=2) + "\n",
        encoding="utf-8",
    )
    return archive


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("output", type=Path)
    payload = parser.add_mutually_exclusive_group()
    payload.add_argument("--wasm", type=Path)
    payload.add_argument("--native", type=Path)
    args = parser.parse_args()
    print(package(args.manifest, args.wasm, args.native, args.output))


if __name__ == "__main__":
    main()
