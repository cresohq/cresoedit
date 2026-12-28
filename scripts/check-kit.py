#!/usr/bin/env python3
"""Checks that the UI kit in kit/ stands on its own (rules: kit/README.md).

    python3 -I scripts/check-kit.py

- A crate of the kit depends on published crates and on other crates of the kit only.
- Its files name neither this app nor any of its crates, and include no file from outside.
- The manifests agree with each other and with the root Cargo.toml.
- The licence texts are there, and no GPUI crate comes from crates.io.
"""

from __future__ import annotations

import posixpath
import re
import sys
import tomllib
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent.parent
PREFIX = "creso-kit"
DEV_PROFILE = {"opt-level": 2, "debug": 0}
DEPENDENCY_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")
# The app, its crates, and its types. `creso-kit` is the kit itself.
APP_NAME = re.compile(r"creso(?![-_]kit(?![a-z]))", re.IGNORECASE)
INCLUDED_FILE = re.compile(r'(?:\binclude(?:_str|_bytes)?!\s*\(\s*|#\[path\s*=\s*)"([^"]+)"')


def dependencies(manifest: dict):
    """Every dependency of a manifest as (key, requirement table)."""
    for table in (manifest, *manifest.get("target", {}).values()):
        for name in DEPENDENCY_TABLES:
            for key, value in table.get(name, {}).items():
                yield key, value if isinstance(value, dict) else {"version": value}


def dependency_errors(folder: str, manifest: dict, folders: set[str]) -> list[str]:
    errors = []
    for key, value in dependencies(manifest):
        if value.get("workspace"):
            errors.append(f"{folder}: `{key}` takes its version from the app's workspace")
        elif "git" in value:
            errors.append(f"{folder}: `{key}` comes from a Git repository")
        elif "path" in value:
            parts = PurePosixPath(value["path"]).parts
            if parts == (".",) or not parts or (len(parts) == 2 and parts[0] == ".." and parts[1] in folders):
                continue
            errors.append(f"{folder}: `{key}` is outside the kit ({value['path']})")
        elif value.get("package", key).replace("_", "-").startswith(("creso", "gpui")):
            errors.append(f"{folder}: `{key}` must be a crate of the kit, by path")
    return errors


def manifest_errors(manifests: dict[str, dict]) -> list[str]:
    """`manifests` maps the folder of each crate to its parsed Cargo.toml."""
    errors = []
    folders = set(manifests)
    lints = None
    for folder, manifest in sorted(manifests.items()):
        package = manifest.get("package", {})
        if package.get("name") != folder or not re.fullmatch(rf"{PREFIX}(-[a-z0-9]+)*", folder):
            errors.append(f"{folder}: folder and crate must have the same name, starting with {PREFIX}")
        if package.get("license") != "Apache-2.0" or package.get("publish") is not False:
            errors.append(f'{folder}: needs license = "Apache-2.0" and publish = false')
        if lints is None:
            lints = manifest.get("lints")
        if not manifest.get("lints") or manifest.get("lints") != lints:
            errors.append(f"{folder}: [lints] differs from the other crates of the kit")
        errors += dependency_errors(folder, manifest, folders)
    return errors


def workspace_errors(root: dict, lock: dict, folders: set[str]) -> list[str]:
    errors = []
    members = {m.removeprefix("kit/") for m in root["workspace"]["members"] if m.startswith("kit/")}
    for folder in sorted(folders ^ members):
        errors.append(f"kit/{folder} must be a folder and a member of the workspace")
    # `[profile.dev.package."*"]` does not cover members of the workspace.
    profiles = root.get("profile", {}).get("dev", {}).get("package", {})
    for folder in sorted(folders):
        if profiles.get(folder) != DEV_PROFILE:
            errors.append(f"Cargo.toml: [profile.dev.package.{folder}] must optimize the crate like the others")
    for name in sorted(n for n in profiles if n.startswith(PREFIX) and n not in folders):
        errors.append(f"Cargo.toml: [profile.dev.package.{name}] names no crate")
    for package in lock.get("package", []):
        if "gpui" in package["name"]:
            errors.append(f"Cargo.lock: {package['name']} is a GPUI crate from outside the kit")
    return errors


def text_errors(name: str, text: str) -> list[str]:
    return [
        f"{name}:{number}: names the app"
        for number, line in enumerate(text.splitlines(), 1)
        if APP_NAME.search(line)
    ]


def path_errors(name: str, text: str) -> list[str]:
    """`name` is the path of a source file, such as `kit/creso-kit/src/lib.rs`."""
    errors = []
    for target in INCLUDED_FILE.findall(text):
        place = posixpath.normpath(posixpath.join(posixpath.dirname(name), target))
        if not place.startswith("kit/"):
            errors.append(f"{name}: includes {place} from outside the kit")
    return errors


def licence_errors(folder: str, texts: list[str]) -> list[str]:
    if any("Apache License" in text and re.search(r"Copyright 20\d\d", text) for text in texts):
        return []
    return [f"{folder}: the Apache licence with its copyright notice is missing"]


def check(root: Path) -> list[str]:
    kit = root / "kit"
    manifests = {p.parent.name: tomllib.loads(p.read_text(encoding="utf-8")) for p in kit.glob("*/Cargo.toml")}
    if not manifests:
        return ["kit/ holds no crate"]
    errors = manifest_errors(manifests)
    errors += workspace_errors(
        tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8")),
        tomllib.loads((root / "Cargo.lock").read_text(encoding="utf-8")),
        set(manifests),
    )
    for folder in sorted(manifests):
        errors += licence_errors(folder, [p.read_text(encoding="utf-8") for p in (kit / folder).glob("LICENSE*")])
    for path in sorted(p for p in kit.rglob("*") if p.is_file()):
        name = path.relative_to(root).as_posix()
        if APP_NAME.search(name):
            errors.append(f"{name}: names the app")
        try:
            text = path.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            continue  # a font or a picture
        errors += text_errors(name, text)
        if path.suffix == ".rs":
            errors += path_errors(name, text)
    return errors


def main() -> int:
    errors = check(ROOT)
    for error in errors:
        print(f"ERROR: {error}", file=sys.stderr)
    if errors:
        print("       The rules of the kit are in kit/README.md.", file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
