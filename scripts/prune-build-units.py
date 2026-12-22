#!/usr/bin/env python3
"""Remove outdated builds of our own crates from Cargo build trees.

Cargo keeps every variant it ever built in `<tree>/debug/build/<package>/<hash>` (each version,
feature set, and changed dependency gets a new hash) and never removes one. For the workspace
crates that is hundreds of copies within two weeks. A removed variant is only built again when it
is needed. Packages from crates.io stay: they rarely change and take the longest to build.

    prune-build-units.py [--max-age-hours N] [--dry-run] <tree>...

Prints how many builds were removed. Run it only while no Cargo runs (see
prune-build-artifacts.sh).
"""

from __future__ import annotations

import argparse
import shutil
import time
from pathlib import Path

# Every package of the workspace starts like this.
OWN_PREFIX = "creso"


def modified(unit: Path) -> float:
    """When Cargo last wrote to the build `unit`."""
    return max(path.stat().st_mtime for path in (unit, *unit.iterdir()))


def outdated(tree: Path, before: float) -> list[Path]:
    """Builds of our own crates in `tree` that Cargo last wrote before the time `before`."""
    found = []
    for package in sorted((tree / "debug" / "build").glob(f"{OWN_PREFIX}*")):
        if package.is_symlink() or not package.is_dir():
            continue
        for unit in sorted(package.iterdir()):
            if unit.is_symlink() or not unit.is_dir():
                continue
            if modified(unit) < before:
                found.append(unit)
    return found


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--max-age-hours", type=float, default=48)
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("trees", nargs="+", type=Path)
    options = parser.parse_args()
    before = time.time() - options.max_age_hours * 3600
    count = 0
    for tree in options.trees:
        for unit in outdated(tree, before):
            count += 1
            if not options.dry_run:
                shutil.rmtree(unit, ignore_errors=True)
    print(count)


if __name__ == "__main__":
    main()
