#!/usr/bin/env python3
"""Checks that the extension template works for a third party. Run with python3 -I.

1. Consistency: the SDK tag in the template's Cargo.toml, the release workflow, the template
   README, and docs/extension-api.md is one and the same, and no newer than the workspace version.
2. Build: the template is copied out of the tree, its git dependency is replaced by the SDK in
   this checkout, and it is built and packaged. A template that does not compile against the
   documented SDK, or a manifest the packager refuses, fails the check.

`--no-build` runs only the consistency part.
"""

import os
import re
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TEMPLATE = ROOT / "crates" / "creso-extension-api" / "template"
DOCS = ROOT / "docs" / "extension-api.md"
TAG = re.compile(r"v\d+\.\d+\.\d+")


def version_tuple(tag):
    return tuple(int(part) for part in tag.lstrip("v").split("."))


def referenced_tags(files):
    """Maps each file to the SDK tags it names (dependency, workflow ref, packager URL)."""
    patterns = (
        re.compile(r'tag\s*=\s*"(v[^"]+)"'),
        re.compile(r"CRESOEDIT_REF:\s*(\S+)"),
        re.compile(r"cresohq/cresoedit/(v\d+\.\d+\.\d+)/scripts/package-addon\.py"),
    )
    found = {}
    for name, text in files.items():
        tags = {m for pattern in patterns for m in pattern.findall(text)}
        if tags:
            found[name] = tags
    return found


def consistency_errors(files, workspace_version):
    errors = []
    found = referenced_tags(files)
    if "Cargo.toml" not in found:
        errors.append("template/Cargo.toml has no `tag = \"vX.Y.Z\"` for creso-extension-api")
        return errors
    expected = found["Cargo.toml"]
    for name in ("release.yml", "README.md", "extension-api.md"):
        if name not in found:
            errors.append(f"{name} does not name the SDK tag {sorted(expected)}")
    for name, tags in found.items():
        if tags != expected:
            errors.append(f"{name} names {sorted(tags)}, the template's Cargo.toml {sorted(expected)}")
    for tag in expected:
        if not TAG.fullmatch(tag):
            errors.append(f"`{tag}` is not a release tag like v1.2.3")
        elif version_tuple(tag) > version_tuple(f"v{workspace_version}"):
            errors.append(f"{tag} is newer than the workspace version {workspace_version}")
    return errors


def workspace_version():
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
    return manifest["workspace"]["package"]["version"]


def read_files():
    return {
        "Cargo.toml": (TEMPLATE / "Cargo.toml").read_text(),
        "release.yml": (TEMPLATE / ".github" / "workflows" / "release.yml").read_text(),
        "README.md": (TEMPLATE / "README.md").read_text(),
        "extension-api.md": DOCS.read_text(),
    }


def build_template():
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    scratch = target / "template-check"
    shutil.rmtree(scratch, ignore_errors=True)
    try:
        shutil.copytree(TEMPLATE, scratch / "project", ignore=shutil.ignore_patterns("target"))
        manifest = scratch / "project" / "Cargo.toml"
        text = manifest.read_text()
        sdk = ROOT / "crates" / "creso-extension-api"
        patched = re.sub(
            r'creso-extension-api\s*=\s*\{[^}]*\}',
            lambda _: f'creso-extension-api = {{ path = "{sdk.as_posix()}" }}',
            text,
        )
        if patched == text:
            return ["could not replace the creso-extension-api dependency in the template"]
        manifest.write_text(patched)
        env = {**os.environ, "CARGO_TARGET_DIR": str(target)}
        project = scratch / "project"
        name = tomllib.loads(patched)["package"]["name"]
        if os.name == "nt":
            name += ".exe"
        build = subprocess.run(["cargo", "build"], cwd=project, env=env)
        if build.returncode != 0:
            return ["the template does not build against the SDK in this checkout"]
        pack = subprocess.run(
            [
                sys.executable, "-X", "utf8", "-I", str(ROOT / "scripts" / "package-addon.py"),
                "extension.toml", str(scratch / "packages"),
                "--native", str(target / "debug" / name),
            ],
            cwd=project,
        )
        if pack.returncode != 0:
            return ["package-addon.py refused the template's extension.toml or binary"]
        return []
    finally:
        shutil.rmtree(scratch, ignore_errors=True)


def main():
    errors = consistency_errors(read_files(), workspace_version())
    if not errors and "--no-build" not in sys.argv:
        errors = build_template()
    for error in errors:
        print(f"ERROR: {error}", file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
