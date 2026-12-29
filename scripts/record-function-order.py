#!/usr/bin/env python3
"""Records which functions CresoEdit uses, for a program that needs less memory (x86-64 Linux).

    python3 -I scripts/record-function-order.py [--binary FILE]

Builds a release program with symbols (or takes FILE, built the same way), uses it in the private
headless session of scripts/bench-app.py (start, open this repository, type, open a large file,
scroll and archive chats, get an answer), and writes scripts/function-order/used.txt. scripts/link-ordered.py
puts these functions next to each other. See docs/performance.md for when to run it.
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import platform
import shutil
import struct
import subprocess
import sys
import tempfile
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

sys.dont_write_bytecode = True  # no scripts/__pycache__ in the checkout
ROOT = Path(__file__).resolve().parent.parent
TRACER = ROOT / "scripts" / "function-order" / "trace.c"

# What every launch needs comes first; then what most people do next.
SCENARIOS = ("no-project", "repository", "type-repository", "type-rust", "type-text", "chats",
             "long-chats", "big-file", "stream-type")

# What only the chat manager uses comes last, so that the editor does not load it.
ROLES = ("editor", "manager")

HEADER = """\
# The functions CresoEdit uses, in the order of their first use. Written by
# scripts/record-function-order.py and read by scripts/link-ordered.py; do not edit.
# Each line is the start of the SHA-256 of a function's readable name.
"""


def load(name: str):
    """A script next to this one as a module (`python3 -I` has no import path for them)."""
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"),
                                                  Path(__file__).with_name(f"{name}.py"))
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


bench = load("bench-app")
link = load("link-ordered")


def build() -> Path:
    command = ["cargo", "rustc", "--locked", "--release", "--package", "creso-app", "--bin",
               "cresoedit", "--message-format=json-render-diagnostics", "--", "-C", "strip=none"]
    done = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, text=True, check=True)
    messages = [json.loads(line) for line in done.stdout.splitlines() if line.startswith("{")]
    return Path(next(message["executable"] for message in reversed(messages)
                     if message.get("executable")))


def functions(readelf: str) -> dict[int, list[str]]:
    """Symbols by address from `readelf -sW`. Only real functions: hand-written assembly keeps
    data between its code, which a breakpoint would change."""
    found: dict[int, list[str]] = {}
    for line in readelf.splitlines():
        part = line.split()
        if len(part) == 8 and part[3] == "FUNC" and part[6] != "UND" and part[2] != "0":
            found.setdefault(int(part[1], 16), []).append(part[7])
    return found


def used_addresses(trace: bytes) -> list[int]:
    count, = struct.unpack_from("<I", trace)
    return list(struct.unpack_from(f"<{count}I", trace, 4))


def merge(runs: list[list[int]]) -> list[int]:
    """All addresses once, each where it was first used."""
    return list(dict.fromkeys(address for run in runs for address in run))


def record_scenario(name: str, binary: Path, work: Path) -> dict[str, list[int]]:
    """The functions the editor and the chat manager use in a scenario, in a session of its own."""
    scenario = next(one for one in bench.SCENARIOS if one.name == name)
    out = work / f"{name}.trace"
    with bench.desk.Session(bench.proc, False) as session:
        files = session.root / "files"
        bench.write_files(files, [scenario])
        session.env.update(LD_PRELOAD=str(work / "trace.so"), CRESO_TRACE_PROGRAM=str(binary),
                           CRESO_TRACE_FUNCTIONS=str(work / "functions"), CRESO_TRACE_OUT=str(out))
        _, error = bench.measure(session, scenario, binary, files)
    if error:
        raise bench.BenchError(f"{name}: {error}")
    used = {}
    for role in ROLES:
        traces = sorted(work.glob(f"{out.name}.{role}.*"), key=lambda file: int(file.suffix[1:]))
        if not traces:
            raise bench.BenchError(f"{name}: no {role} was recorded")
        used[role] = merge([used_addresses(file.read_bytes()) for file in traces])
    bench.log(f"{name}: " + ", ".join(f"{role} {len(used[role])}" for role in ROLES) + " functions")
    return used


def record(binary: Path, work: Path) -> list[str]:
    """The symbols of all functions that ran, in the order of their first use."""
    listing = subprocess.run(["readelf", "-sW", str(binary)], capture_output=True, text=True, check=True)
    names = functions(listing.stdout)
    if len(names) < 10_000:
        raise bench.BenchError(f"{binary} has no symbols; build it with `-C strip=none`")
    (work / "functions").write_bytes(struct.pack(f"<{len(names)}I", *sorted(names)))
    subprocess.run(["cc", "-O2", "-Wall", "-Wextra", "-fPIC", "-shared", "-o", str(work / "trace.so"),
                    str(TRACER)], check=True)
    # At once: nothing is timed here. Processes, because a session handles signals.
    with ProcessPoolExecutor(max_workers=4) as pool:
        runs = [pool.submit(record_scenario, name, binary, work) for name in SCENARIOS]
        recorded = [run.result() for run in runs]
    used = merge([run[role] for role in ROLES for run in recorded])
    return [symbol for address in used for symbol in names[address]]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--binary", type=bench.executable, metavar="FILE",
                        help="a release program built with `-C strip=none`")
    args = parser.parse_args()
    if sys.platform != "linux" or platform.machine() != "x86_64":
        bench.log("ERROR: this runs on x86-64 Linux only.")
        return 1
    missing = [tool for tool in (*bench.desk.TOOLS, "readelf", "c++filt", "cc") if not shutil.which(tool)]
    if missing:
        bench.log("ERROR: not installed: " + ", ".join(missing))
        return 1
    try:
        with tempfile.TemporaryDirectory(prefix="creso-function-order-") as folder:
            work = Path(folder)
            # A copy: another build must not replace the program while it runs.
            binary = Path(shutil.copy(args.binary or build(), work / "cresoedit"))
            symbols = record(binary, work)
    except (bench.BenchError, OSError, subprocess.CalledProcessError) as error:
        bench.log(f"ERROR: {error}")
        return 1
    keys = dict.fromkeys(link.name_key(name) for name in link.demangle(symbols))
    link.ORDER.write_text(HEADER + "\n".join(keys) + "\n")
    bench.log(f"Wrote {len(keys)} functions to {link.ORDER.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
