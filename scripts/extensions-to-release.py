#!/usr/bin/env python3
"""Compare first-party extension manifests with their published sources, offline."""

import argparse
from pathlib import Path
import re
import runpy
import subprocess
import sys
import tomllib

version_key = runpy.run_path(str(Path(__file__).with_name("sign-addon-catalog.py")))["version_key"]
LEDGER = Path("extensions/released.toml")
SDK = "crates/creso-extension-api"
GUIDE = 'docs/releasing.md, "Publish extensions before each app release"'


def git(*args):
    return subprocess.check_output(["git", *args])


PROTOCOLS = tuple(f"{SDK}/src/{name}.rs" for name in ("extension", "session", "protocol"))
VERSION_CONST = re.compile(rb"^pub const VERSION: u32 = (\d+);\r?$", re.MULTILINE)


def protocol_version(source, path):
    match = VERSION_CONST.search(source)
    if match is None:
        raise ValueError(f"Cannot read `pub const VERSION: u32` from {path}")
    return int(match.group(1))


def protocol_raised(commit, cache={}):
    """True when a protocol version in the working tree is above the one at `commit`."""
    if commit not in cache:
        raised = False
        for path in PROTOCOLS:
            try:
                recorded = git("show", f"{commit}:{path}")
            except subprocess.CalledProcessError as error:
                raise ValueError(f"Cannot read {path} at {commit}") from error
            current = protocol_version(Path(path).read_bytes(), path)
            raised |= current > protocol_version(recorded, f"{path} at {commit}")
        cache[commit] = raised
    return cache[commit]


def changed(commit, folder):
    """Own sources changed, or a protocol version went up since `commit`.

    Additive SDK changes keep every protocol version and need no extension release (N-1 rule).
    """
    if not re.fullmatch("[0-9a-f]{40}", commit):
        raise ValueError(f"Invalid release commit for {folder}")
    paths = ("--", str(folder))
    return bool(
        git("diff", "--name-only", commit, *paths)
        or git("ls-files", "--others", "--exclude-standard", *paths)
        or protocol_raised(commit)
    )


def compare(releases, check):
    failed = False
    for manifest in sorted(Path("extensions").glob("*/extension.toml")):
        name = manifest.parent.name
        version = tomllib.loads(manifest.read_text())["version"]
        current = version_key(version)
        previous = releases.get(name)
        if previous is None or current > version_key(previous["version"]):
            if not check:
                old = previous["version"] if previous else "unpublished"
                print(f"{name}: {old} → {version}")
        elif current < version_key(previous["version"]) or changed(previous["commit"], manifest.parent):
            print(f"{name}: bump the version in {manifest} above {previous['version']}", file=sys.stderr)
            failed = True
    return int(failed)


def require_published(releases):
    """Fails while a manifest is newer than its published version. Reads no Git history."""
    pending = []
    for manifest in sorted(Path("extensions").glob("*/extension.toml")):
        name = manifest.parent.name
        version = tomllib.loads(manifest.read_text())["version"]
        previous = releases.get(name)
        if previous is None or version_key(version) > version_key(previous["version"]):
            old = previous["version"] if previous else "unpublished"
            pending.append(f"{name}: {old} → {version}")
    if pending:
        print("Publish these extensions before the app release:", file=sys.stderr)
        for line in pending:
            print(f"  {line}", file=sys.stderr)
        print(f"See {GUIDE}.", file=sys.stderr)
    return int(bool(pending))


def record(releases, name, commit):
    """Run in the checkout of main with the published manifests under source/."""
    if not re.fullmatch("[a-z0-9-]+", name) or not re.fullmatch("[0-9a-f]{40}", commit):
        raise ValueError("Invalid package or source commit")
    manifest = Path("source/extensions") / name / "extension.toml"
    version = tomllib.loads(manifest.read_text())["version"]
    current = version_key(version)
    if name in releases and current <= version_key(releases[name]["version"]):
        # Adding a platform to an existing release keeps its original source.
        return
    releases[name] = {"version": version, "commit": commit}
    LEDGER.write_text("".join(
        f'{key} = {{ version = "{row["version"]}", commit = "{row["commit"]}" }}\n'
        for key, row in sorted(releases.items())
    ))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--require-published", action="store_true",
                      help="fail while any extension still has to be published")
    mode.add_argument("--record", nargs=2, metavar=("PACKAGE", "COMMIT"))
    args = parser.parse_args()
    if args.require_published and not LEDGER.exists():
        # Releases before the ledger existed (v3.0.0 and older) cannot be checked.
        print(f"No {LEDGER}: this release predates first-party extension tracking.")
        return 0
    releases = tomllib.loads(LEDGER.read_text())
    if args.record:
        record(releases, *args.record)
        return 0
    if args.require_published:
        return require_published(releases)
    return compare(releases, args.check)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except ValueError as error:
        print(f"error: {error}", file=sys.stderr)
        sys.exit(2)
