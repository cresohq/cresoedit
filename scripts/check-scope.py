#!/usr/bin/env python3
"""Works out what `./scripts/check.sh --changed` and `--small` have to check.

Reads the changed files (against the merge base with origin/main, plus uncommitted and untracked
files), maps them to workspace packages, and adds every package that depends on one of them.
With `--small`, only the changed package itself is checked, and changes that can affect more than
that are refused (see `small_refusal`). Prints shell assignments for check.sh to `eval`:

    FULL=0            1 when a workspace-wide file changed (then everything is checked)
    PACKAGES='a b'    packages to lint, document, and test
    LIBS='a'          those of them with a library (doctests need one)
    PERF=0            1 when creso-ui is among them (render-count check)
    JS=0              1 when the Remote Companion changed (its JavaScript tests)
    DENY=0            1 when dependencies may have changed (cargo-deny)
    VENDOR=0          1 when a vendored crate changed (the vendored gpui-base test suite)
    SDK=0             1 when the extension SDK, its dependencies, or its packaging check changed
    REASON='...'      one line for the log

Base ref: CRESO_CHECK_BASE, else `git merge-base HEAD origin/main`, else HEAD.
"""

import json
import os
import shlex
import subprocess
import sys
from pathlib import PurePosixPath

# Files whose change can affect every package.
WORKSPACE_FILES = {
    "Cargo.toml",
    "Cargo.lock",
    "clippy.toml",
    "rustfmt.toml",
    ".rustfmt.toml",
    "rust-toolchain",
    "rust-toolchain.toml",
}
WORKSPACE_DIRS = (".cargo/", "vendor/")
DENY_FILES = {"Cargo.lock", "deny.toml"}
PERF_PACKAGE = "creso-ui"
JS_PREFIX = "crates/creso-remote/"
VENDOR_PREFIX = "vendor/"
VENDOR_CHECK_FILES = {"scripts/check-vendor-tests.sh"}
SDK_PACKAGE = "creso-extension-api"
SDK_CHECK_FILES = {"scripts/sdk-release.py", "scripts/check.sh"}


def package_dirs(metadata):
    """Maps package name to its folder relative to the workspace root."""
    root = metadata["workspace_root"].replace("\\", "/").rstrip("/") + "/"
    dirs = {}
    for package in metadata["packages"]:
        manifest = package["manifest_path"].replace("\\", "/")
        if manifest.startswith(root):
            manifest = manifest[len(root):]
        dirs[package["name"]] = str(PurePosixPath(manifest).parent)
    return dirs


def path_dependencies(metadata):
    """Maps package name to the workspace packages it depends on (any kind)."""
    names = {package["name"] for package in metadata["packages"]}
    return {
        package["name"]: {
            dep["name"]
            for dep in package["dependencies"]
            if dep.get("path") and dep["name"] in names
        }
        for package in metadata["packages"]
    }


def library_packages(metadata):
    """Names of packages with a library target (a package without target data counts as one)."""
    libs = set()
    for package in metadata["packages"]:
        targets = package.get("targets")
        if targets is None or any(
            kind in ("lib", "rlib", "proc-macro")
            for target in targets
            for kind in target.get("kind", [])
        ):
            libs.add(package["name"])
    return libs


def owning_package(path, dirs):
    """The package whose folder contains `path` (deepest folder wins), or None."""
    best = None
    best_len = -1
    for name, folder in dirs.items():
        prefix = folder.rstrip("/") + "/"
        if path.startswith(prefix) and len(prefix) > best_len:
            best, best_len = name, len(prefix)
    return best


def with_dependents(packages, deps):
    """`packages` plus every package that depends on one of them, transitively."""
    result = set(packages)
    changed = True
    while changed:
        changed = False
        for name, uses in deps.items():
            if name not in result and uses & result:
                result.add(name)
                changed = True
    return result


def small_refusal(files, metadata):
    """Why `files` are not a small change, or None when checking one package is enough."""
    result = scope(files, metadata, small=True)
    if result["FULL"] == "1" or result["DENY"] == "1":
        return "workspace files or dependencies changed"
    if result["SDK"] == "1":
        return "the extension SDK or its packaging check changed"
    if len(result["PACKAGES"].split()) > 1:
        return "more than one package changed: " + result["PACKAGES"]
    return None


def scope(files, metadata, small=False):
    """Returns the assignments for check.sh as a dict. `small` leaves out dependents."""
    dirs = package_dirs(metadata)
    deps = path_dependencies(metadata)
    full_reasons = sorted(
        f for f in files if f in WORKSPACE_FILES or f.startswith(WORKSPACE_DIRS)
    )
    deny = any(
        f in DENY_FILES or PurePosixPath(f).name == "Cargo.toml" for f in files
    )
    js = any(f.startswith(JS_PREFIX) for f in files)
    vendor = any(f.startswith(VENDOR_PREFIX) or f in VENDOR_CHECK_FILES for f in files)
    if full_reasons:
        packages = set(dirs)
        reason = "workspace files changed: " + ", ".join(full_reasons[:5])
    else:
        direct = {p for p in (owning_package(f, dirs) for f in files) if p}
        packages = direct if small else with_dependents(direct, deps)
        if direct and small:
            reason = "changed: {}; without dependents".format(" ".join(sorted(direct)))
        elif direct:
            reason = "changed: {}; with dependents: {} packages".format(
                " ".join(sorted(direct)), len(packages)
            )
        else:
            reason = "no Rust package changed"
    return {
        "FULL": "1" if full_reasons else "0",
        "PACKAGES": " ".join(sorted(packages)),
        "LIBS": " ".join(sorted(packages & library_packages(metadata))),
        "PERF": "1" if PERF_PACKAGE in packages else "0",
        "JS": "1" if js or full_reasons else "0",
        "DENY": "1" if deny or full_reasons else "0",
        "VENDOR": "1" if vendor else "0",
        "SDK": "1" if SDK_PACKAGE in packages or SDK_CHECK_FILES & set(files) else "0",
        "REASON": reason,
    }


def git_lines(*args):
    out = subprocess.run(
        ["git", *args], check=True, capture_output=True, text=True
    ).stdout
    return [line for line in out.splitlines() if line]


def changed_files():
    base = os.environ.get("CRESO_CHECK_BASE", "")
    if not base:
        try:
            base = git_lines("merge-base", "HEAD", "origin/main")[0]
        except (subprocess.CalledProcessError, IndexError):
            base = "HEAD"
    files = set(git_lines("diff", "--name-only", base))
    files.update(git_lines("ls-files", "--others", "--exclude-standard"))
    return sorted(files)


def main():
    metadata = json.loads(
        subprocess.run(
            ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
            check=True,
            capture_output=True,
            text=True,
        ).stdout
    )
    files = changed_files()
    small = "--small" in sys.argv[1:]
    refusal = small_refusal(files, metadata) if small else None
    if refusal:
        print(f"ERROR: not a small change ({refusal}). Run ./scripts/check.sh.", file=sys.stderr)
        return 1
    for key, value in scope(files, metadata, small).items():
        print(f"{key}={shlex.quote(value)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
