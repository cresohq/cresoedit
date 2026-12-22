#!/usr/bin/env python3
"""Checks that the extension template works for a third party. Run with python3 -I.

1. Consistency. The template depends on the SDK in one of two forms:
   - a git tag (before the SDK is on crates.io): the tag in the template's Cargo.toml, the
     release workflow, the template README, and docs/extension-api.md is one and the same;
   - a crates.io version requirement (after `scripts/sdk-release.py switch-template`): the
     template's Cargo.toml and docs/extension-api.md name the same requirement, and it matches
     the SDK version in this checkout. The packager tag in the release workflow, the template
     README, and docs/extension-api.md is one and the same.
   Every tag is a release tag no newer than the workspace version.
2. Build: the template is copied out of the tree, its SDK dependency is replaced by the SDK in
   this checkout, and it is built and packaged. A template that does not compile against the
   documented SDK, or a manifest the packager refuses, fails the check.

`--no-build` runs only the consistency part.
"""

import hashlib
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
SDK_MANIFEST = ROOT / "crates" / "creso-extension-api" / "Cargo.toml"
TAG = re.compile(r"v\d+\.\d+\.\d+")
# `creso-extension-api = "1.2.0"` or `creso-extension-api = { version = "1.2.0" }`.
REQUIREMENT = re.compile(
    r'^creso-extension-api\s*=\s*(?:"([^"]+)"|\{\s*version\s*=\s*"([^"]+)"\s*\})',
    re.MULTILINE,
)
DEPENDENCY = re.compile(r'creso-extension-api\s*=\s*(?:\{[^}]*\}|"[^"]*")')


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


def requirements(text):
    """The crates.io version requirements of creso-extension-api in `text`."""
    return {plain or table for plain, table in REQUIREMENT.findall(text)}


def requirement_errors(requirement, sdk_version):
    """A requirement must be a plain `X[.Y[.Z]]` that the SDK in this checkout satisfies."""
    if not re.fullmatch(r"\d+(\.\d+){0,2}", requirement):
        return [f"`{requirement}` is not a plain version requirement like \"1.2.0\""]
    wanted = tuple(int(part) for part in requirement.split("."))
    current = version_tuple(sdk_version)
    # An older major stays valid: the template moves to a new major only once it is published.
    if wanted > current[: len(wanted)]:
        return [f"the template requires creso-extension-api {requirement}, the checkout has {sdk_version}"]
    return []


def consistency_errors(files, workspace_version, sdk_version):
    errors = []
    found = referenced_tags(files)
    required = requirements(files["Cargo.toml"])
    if "Cargo.toml" in found:
        expected = found["Cargo.toml"]
        tagged = ("release.yml", "README.md", "extension-api.md")
        source = "the template's Cargo.toml"
    elif len(required) == 1:
        expected = found.get("release.yml", set())
        tagged = ("README.md", "extension-api.md")
        source = "the template's release workflow"
        if not expected:
            errors.append("release.yml does not name the packager tag in `CRESOEDIT_REF`")
        (requirement,) = required
        errors += requirement_errors(requirement, sdk_version)
        if requirements(files["extension-api.md"]) != required:
            errors.append(f"extension-api.md does not name the template's requirement \"{requirement}\"")
    else:
        errors.append(
            "template/Cargo.toml has neither a `tag = \"vX.Y.Z\"` nor one version requirement "
            "for creso-extension-api"
        )
        return errors
    for name in tagged:
        if name not in found:
            errors.append(f"{name} does not name the SDK tag {sorted(expected)}")
    for name, tags in found.items():
        if tags != expected:
            errors.append(f"{name} names {sorted(tags)}, {source} {sorted(expected)}")
    for tag in expected:
        if not TAG.fullmatch(tag):
            errors.append(f"`{tag}` is not a release tag like v1.2.3")
        elif version_tuple(tag) > version_tuple(f"v{workspace_version}"):
            errors.append(f"{tag} is newer than the workspace version {workspace_version}")
    return errors


def workspace_version():
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
    return manifest["workspace"]["package"]["version"]


def sdk_version():
    return tomllib.loads(SDK_MANIFEST.read_text())["package"]["version"]


def read_files():
    return {
        "Cargo.toml": (TEMPLATE / "Cargo.toml").read_text(),
        "release.yml": (TEMPLATE / ".github" / "workflows" / "release.yml").read_text(),
        "README.md": (TEMPLATE / "README.md").read_text(),
        "extension-api.md": DOCS.read_text(),
    }


def build_template():
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    # Worktrees share one target folder: a name per checkout keeps parallel checks apart.
    checkout = hashlib.sha256(str(ROOT).encode()).hexdigest()[:8]
    scratch = target / f"template-check-{checkout}"
    shutil.rmtree(scratch, ignore_errors=True)
    try:
        shutil.copytree(TEMPLATE, scratch / "project", ignore=shutil.ignore_patterns("target"))
        manifest = scratch / "project" / "Cargo.toml"
        text = manifest.read_text()
        sdk = ROOT / "crates" / "creso-extension-api"
        patched = DEPENDENCY.sub(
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
    errors = consistency_errors(read_files(), workspace_version(), sdk_version())
    if not errors and "--no-build" not in sys.argv:
        errors = build_template()
    for error in errors:
        print(f"ERROR: {error}", file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
