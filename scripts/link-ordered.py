#!/usr/bin/env python3
"""A linker for release builds on Linux that puts the functions in use next to each other.

    cargo rustc --release -p creso-app --bin cresoedit -- -C linker=scripts/link-ordered.py

The kernel loads program code in blocks, so functions that run at the start and while typing cost
far more memory when they are spread over the whole program. scripts/function-order/used.txt lists
the functions that ran, in the order of their first use (scripts/record-function-order.py makes
it). This script looks up which symbols of the build they are, hands lld a file with their order,
and runs the C compiler as Rust does.

A function that no longer exists is skipped, and one that is not listed stays where lld puts it.
With another linker than lld, nothing is changed, unless CRESO_REQUIRE_FUNCTION_ORDER=1 makes that
an error. See docs/performance.md.
"""

from __future__ import annotations

import hashlib
import os
import re
import shlex
import subprocess
import sys
import tempfile
from pathlib import Path

ORDER = Path(__file__).resolve().parent / "function-order" / "used.txt"
# Below this share of known functions the list is too old to say nothing about it.
STALE = 0.8
# LLVM renames a local function that another module uses; the number differs per build.
LLVM_SUFFIX = re.compile(r"\.llvm\.\d+")
# `serde[1f0c…]::`: changes with the version and features of a crate and of all it depends on.
# An array or slice type, `[u8; 4]`, never follows a name directly.
CRATE_HASH = re.compile(r"(?<=\w)\[[0-9a-f]+\]")


def expand(args: list[str]) -> list[str]:
    """The arguments with those from `@file`, which Rust uses for a long command line."""
    out = []
    for arg in args:
        out += shlex.split(Path(arg[1:]).read_text()) if arg.startswith("@") else [arg]
    return out


def uses_lld(args: list[str]) -> bool:
    return any(arg.startswith("-fuse-ld=") and arg.endswith("lld") for arg in args)


def object_files(args: list[str]) -> list[str]:
    return [arg for arg in args if arg.endswith((".o", ".rlib", ".a")) and os.path.isfile(arg)]


def demangle(symbols: list[str]) -> list[str]:
    """Readable names without crate hashes, so that they stay the same when a dependency changes."""
    plain = [LLVM_SUFFIX.sub("", symbol) for symbol in symbols]
    done = subprocess.run(["c++filt"], input="\n".join(plain) + "\n", capture_output=True,
                          text=True, check=True)
    names = [CRATE_HASH.sub("", name) for name in done.stdout.splitlines()]
    if len(names) != len(symbols):
        raise ValueError(f"c++filt returned {len(names)} names for {len(symbols)} symbols")
    return names


def name_key(name: str) -> str:
    """What the list stores: the names themselves would take a megabyte."""
    return hashlib.sha256(name.encode()).hexdigest()[:10]


def read_order(text: str) -> list[str]:
    return [line for line in text.splitlines() if line and not line.startswith("#")]


def defined_functions(files: list[str]) -> list[str]:
    # Members without symbols, such as a crate's metadata, make nm complain, but not fail.
    done = subprocess.run(["nm", "-p", "--defined-only", "--format=posix", *files],
                          capture_output=True, text=True, errors="replace")
    fields = (line.split(" ") for line in done.stdout.splitlines())
    found = {part[0] for part in fields if len(part) >= 2 and part[1] in ("t", "T", "w", "W")}
    if not found:
        raise ValueError(f"nm found no functions: {done.stderr.strip()[-300:]}")
    return sorted(found)


def ordered_symbols(order: list[str], symbols: list[str], names: list[str]) -> tuple[list[str], int]:
    """The symbols of the listed functions in the order of the list, and how many were found.

    Several symbols can share a name, for example a generic function that two crates use.
    """
    by_key: dict[str, list[str]] = {}
    for symbol, name in zip(symbols, names):
        by_key.setdefault(name_key(name), []).append(symbol)
    found = [by_key[key] for key in order if key in by_key]
    return [symbol for group in found for symbol in group], len(found)


def main(args: list[str]) -> int:
    linker = os.environ.get("CRESO_CC", "cc")
    try:
        expanded = expand(args)
        if not uses_lld(expanded):
            raise ValueError("the build does not link with lld")
        order = read_order(ORDER.read_text())
        symbols = defined_functions(object_files(expanded))
        ordered, found = ordered_symbols(order, symbols, demangle(symbols))
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        # A program with scattered functions works just as well, but packages should not have one.
        if os.environ.get("CRESO_REQUIRE_FUNCTION_ORDER") == "1":
            sys.stderr.write(f"The functions could not be ordered: {error}\n")
            return 1
        sys.stderr.write(f"Functions are not ordered: {error}\n")
        os.execvp(linker, [linker, *args])
    if found < len(order) * STALE:
        sys.stderr.write(f"Only {found} of the {len(order)} listed functions are in this build. "
                         "Run scripts/record-function-order.py for a new list.\n")
    # A closed file in a folder: Windows does not let the linker read a file that is open here.
    with tempfile.TemporaryDirectory(prefix="creso-function-order-") as folder:
        file = Path(folder) / "order.txt"
        file.write_text("\n".join(ordered) + "\n")
        extra = [f"-Wl,--symbol-ordering-file={file}", "-Wl,--no-warn-symbol-ordering"]
        return subprocess.run([linker, *args, *extra]).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
