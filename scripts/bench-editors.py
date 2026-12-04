#!/usr/bin/env python3
"""Compare startup time, memory, and idle CPU of installed macOS code editors.

Every editor opens the same throwaway clone of this repository with a fresh,
isolated profile and no user extensions. The script measures:

* startup: exec -> first on-screen window in the CoreGraphics window list
  (median of N runs, after one discarded warm-up run that also creates the
  profile; see scripts/bench-winwait.swift, no Accessibility rights needed)
* memory after a settle period: summed RSS and macOS physical footprint
  (`footprint`) of the whole process tree, median of M launches
* idle CPU of the process tree after the settle period

It only signals processes it launched itself (and their children) and skips an
editor that is already running, so open editor sessions are never touched.

Usage:
    python3 -I scripts/bench-editors.py [--runs 5] [--mem-runs 3] [--settle 30]
        [--only "Zed,Visual Studio Code"] [--include-cresoedit]
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import plistlib
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from dataclasses import asdict, dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
APPS = Path("/Applications")
OPEN_FILE = "README.md"


@dataclass
class Editor:
    name: str
    app: str
    kind: str  # "electron", "zed", "sublime", "native"
    note: str = ""


EDITORS = [
    Editor("Visual Studio Code", "Visual Studio Code.app", "electron"),
    Editor("Cursor", "Cursor.app", "electron"),
    Editor("Devin Desktop (formerly Windsurf)", "Devin.app", "electron"),
    Editor("Antigravity", "Antigravity.app", "electron"),
    Editor("Zed", "Zed.app", "zed"),
    Editor("Sublime Text", "Sublime Text.app", "sublime"),
]
CRESOEDIT = Editor("CresoEdit", "CresoEdit.app", "native", "opens its saved session")


@dataclass
class Result:
    name: str
    version: str
    bundle_mib: float
    startup_ms: list[int] = field(default_factory=list)
    rss_mib: list[float] = field(default_factory=list)
    footprint_mib: list[float] = field(default_factory=list)
    idle_cpu: list[float] = field(default_factory=list)
    processes: list[int] = field(default_factory=list)
    error: str = ""


def log(msg: str) -> None:
    sys.stderr.write(msg + "\n")
    sys.stderr.flush()


def bundle_info(app: Path) -> tuple[Path, str]:
    with (app / "Contents" / "Info.plist").open("rb") as fh:
        info = plistlib.load(fh)
    exe = app / "Contents" / "MacOS" / info["CFBundleExecutable"]
    version = str(info.get("CFBundleShortVersionString", "?"))
    return exe, version


def bundle_mib(app: Path) -> float:
    out = subprocess.run(["du", "-sk", str(app)], capture_output=True, text=True, check=True)
    return int(out.stdout.split()[0]) / 1024


def launch_args(ed: Editor, exe: Path, profile: Path, project: Path) -> list[str]:
    target = [str(project), str(project / OPEN_FILE)]
    if ed.kind == "electron":
        return [
            str(exe),
            f"--user-data-dir={profile / 'data'}",
            f"--extensions-dir={profile / 'extensions'}",
            "--disable-extensions",
            "--skip-welcome",
            "--skip-release-notes",
            "--disable-workspace-trust",
            "--new-window",
            *target,
        ]
    if ed.kind == "zed":
        return [str(exe), "--user-data-dir", str(profile), *target]
    if ed.kind == "sublime":
        return [str(exe), "--safe-mode", *target]
    return [str(exe)]


def all_pids() -> dict[int, list[int]]:
    out = subprocess.run(["ps", "-axo", "pid=,ppid="], capture_output=True, text=True, check=True)
    children: dict[int, list[int]] = {}
    for line in out.stdout.splitlines():
        parts = line.split()
        if len(parts) == 2:
            children.setdefault(int(parts[1]), []).append(int(parts[0]))
    return children


def tree(root: int) -> list[int]:
    children = all_pids()
    seen: list[int] = []
    stack = [root]
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        seen.append(pid)
        stack.extend(children.get(pid, []))
    return seen


def running_from(exe: Path) -> list[int]:
    """PIDs of a running main executable (helpers such as crash handlers don't count)."""
    out = subprocess.run(["ps", "-axo", "pid=,comm="], capture_output=True, text=True, check=True)
    pids = []
    for line in out.stdout.splitlines():
        pid_s, _, comm = line.strip().partition(" ")
        if comm.strip() == str(exe):
            pids.append(int(pid_s))
    return pids


WINWAIT: Path | None = None


def build_winwait(work: Path) -> Path:
    """Compiles the CoreGraphics window probe (needs no Accessibility rights)."""
    out = work / "bench-winwait"
    subprocess.run(
        ["swiftc", "-O", "-o", str(out), str(ROOT / "scripts" / "bench-winwait.swift")],
        check=True,
    )
    return out


def wait_for_window(proc: subprocess.Popen[bytes], timeout: float) -> bool:
    if WINWAIT is None:
        raise RuntimeError("window probe not built")
    probe = subprocess.run([str(WINWAIT), str(timeout), str(proc.pid)])
    return probe.returncode == 0 and proc.poll() is None


def stop(proc: subprocess.Popen[bytes]) -> None:
    pids = tree(proc.pid)
    for pid in pids:
        try:
            os.kill(pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline and any(alive(p) for p in pids):
        time.sleep(0.2)
    for pid in pids:
        if alive(pid):
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        pass
    time.sleep(1.0)


def kill_strays(marker: Path) -> None:
    """Kills detached helpers (e.g. crash handlers) whose command line names our temp dir."""
    out = subprocess.run(["ps", "-axww", "-o", "pid=,command="], capture_output=True, text=True)
    for line in out.stdout.splitlines():
        pid_s, _, command = line.strip().partition(" ")
        if str(marker) in command and int(pid_s) != os.getpid():
            try:
                os.kill(int(pid_s), signal.SIGTERM)
            except (ProcessLookupError, ValueError):
                pass


def alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def rss_mib(pids: list[int]) -> float:
    out = subprocess.run(
        ["ps", "-o", "rss=", "-p", ",".join(map(str, pids))], capture_output=True, text=True
    )
    return sum(int(x) for x in out.stdout.split()) / 1024


def footprint_mib(pids: list[int]) -> float:
    with tempfile.NamedTemporaryFile(suffix=".json", delete=False) as fh:
        path = Path(fh.name)
    try:
        args = ["footprint", "-f", "bytes", "-j", str(path)]
        for pid in pids:
            args += ["-p", str(pid)]
        subprocess.run(args, capture_output=True, text=True, timeout=120)
        data = json.loads(path.read_text() or "{}")
    except (subprocess.TimeoutExpired, json.JSONDecodeError, OSError):
        return float("nan")
    finally:
        path.unlink(missing_ok=True)
    total = 0
    for proc in data.get("processes", []):
        total += int(proc.get("footprint", 0))
    return total / (1024 * 1024)


def cpu_seconds(pids: list[int]) -> float:
    out = subprocess.run(
        ["ps", "-o", "time=", "-p", ",".join(map(str, pids))], capture_output=True, text=True
    )
    total = 0.0
    for t in out.stdout.split():
        days = 0
        if "-" in t:
            d, t = t.split("-", 1)
            days = int(d)
        bits = [float(x) for x in t.split(":")]
        while len(bits) < 3:
            bits.insert(0, 0.0)
        h, m, s = bits[-3:]
        total += days * 86400 + h * 3600 + m * 60 + s
    return total


def bench_editor(ed: Editor, args: argparse.Namespace, work: Path, project: Path) -> Result:
    app = APPS / ed.app
    exe, version = bundle_info(app)
    res = Result(ed.name, version, round(bundle_mib(app), 1))
    busy = running_from(exe)
    if busy:
        res.error = "already running - skipped so open sessions stay untouched"
        log(f"  ! {ed.name}: {res.error}")
        for pid in busy:
            cmd_out = subprocess.run(
                ["ps", "-o", "command=", "-p", str(pid)], capture_output=True, text=True
            )
            log(f"    pid {pid}: {cmd_out.stdout.strip()[:160]}")
        return res
    profile = work / "p" / app.stem.replace(" ", "")[:12]
    profile.mkdir(parents=True, exist_ok=True)
    cmd = launch_args(ed, exe, profile, project)

    def stop_all(proc: subprocess.Popen[bytes]) -> None:
        stop(proc)
        kill_strays(work)

    def launch() -> subprocess.Popen[bytes]:
        return subprocess.Popen(
            cmd,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            stdin=subprocess.DEVNULL,
            cwd=project,
            start_new_session=True,
        )

    for i in range(args.runs + 1):
        start = time.monotonic()
        proc = launch()
        ok = wait_for_window(proc, args.timeout)
        elapsed = int((time.monotonic() - start) * 1000)
        if not ok:
            stop_all(proc)
            res.error = f"no window within {args.timeout}s (run {i})"
            log(f"  ! {ed.name}: {res.error}")
            return res
        if i == 0:
            log(f"  warm-up: {elapsed} ms (discarded)")
            time.sleep(args.warmup_settle)
        else:
            res.startup_ms.append(elapsed)
            log(f"  startup {i}/{args.runs}: {elapsed} ms")
        stop_all(proc)

    for i in range(args.mem_runs):
        proc = launch()
        if not wait_for_window(proc, args.timeout):
            stop_all(proc)
            res.error = "no window during memory run"
            return res
        time.sleep(args.settle)
        pids = [p for p in tree(proc.pid) if alive(p)]
        res.processes.append(len(pids))
        res.rss_mib.append(round(rss_mib(pids), 1))
        res.footprint_mib.append(round(footprint_mib(pids), 1))
        before = cpu_seconds(pids)
        time.sleep(args.idle)
        pids = [p for p in tree(proc.pid) if alive(p)]
        res.idle_cpu.append(round(max(0.0, cpu_seconds(pids) - before) / args.idle * 100, 1))
        log(
            f"  memory {i + 1}/{args.mem_runs}: {res.footprint_mib[-1]} MiB footprint, "
            f"{res.rss_mib[-1]} MiB RSS, {res.processes[-1]} processes, "
            f"{res.idle_cpu[-1]}% idle CPU"
        )
        stop_all(proc)
    return res


def med(values: list[float]) -> str:
    return f"{statistics.median(values):,.0f}" if values else "-"


def med1(values: list[float]) -> str:
    return f"{statistics.median(values):.1f}" if values else "-"


def markdown(results: list[Result], args: argparse.Namespace, machine: str) -> str:
    lines = [
        f"Editor comparison - {time.strftime('%Y-%m-%d')}, {machine}",
        "",
        "| Editor | Version | Startup (median) | Memory footprint | RSS | Processes | Idle CPU | App size |",
        "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    for r in results:
        if r.error and not r.footprint_mib:
            lines.append(f"| {r.name} | {r.version} | {r.error} | | | | | |")
            continue
        lines.append(
            f"| {r.name} | {r.version} | {med(r.startup_ms)} ms | {med(r.footprint_mib)} MiB "
            f"| {med(r.rss_mib)} MiB | {med(r.processes)} | {med1(r.idle_cpu)} % "
            f"| {r.bundle_mib:,.0f} MiB |"
        )
    lines += [
        "",
        f"Startup: exec -> first window, median of {args.runs} runs after one warm-up. "
        f"Memory and CPU: whole process tree {args.settle} s after the first window, "
        f"median of {args.mem_runs} launches; idle CPU averaged over {args.idle} s "
        "(100 % = one core).",
    ]
    return "\n".join(lines) + "\n"


def machine_label() -> str:
    chip = subprocess.run(
        ["sysctl", "-n", "machdep.cpu.brand_string"], capture_output=True, text=True
    ).stdout.strip()
    mem = int(
        subprocess.run(["sysctl", "-n", "hw.memsize"], capture_output=True, text=True).stdout
    )
    return f"{chip}, {mem // 2**30} GB RAM, macOS {platform.mac_ver()[0]}"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--mem-runs", type=int, default=3)
    parser.add_argument("--settle", type=float, default=30)
    parser.add_argument("--idle", type=float, default=10)
    parser.add_argument("--warmup-settle", type=float, default=10)
    parser.add_argument("--timeout", type=float, default=60)
    parser.add_argument("--only", default="", help="comma-separated editor names")
    parser.add_argument("--include-cresoedit", action="store_true")
    parser.add_argument("--out", type=Path, default=ROOT / "target" / "bench")
    args = parser.parse_args()

    if sys.platform != "darwin":
        log("ERROR: bench-editors.py supports macOS only.")
        return 1

    editors = EDITORS + ([CRESOEDIT] if args.include_cresoedit else [])
    if args.only:
        wanted = {n.strip().lower() for n in args.only.split(",")}
        editors = [e for e in editors if e.name.lower() in wanted or e.app.lower() in wanted]
    editors = [e for e in editors if (APPS / e.app).is_dir()]
    if not editors:
        log("ERROR: none of the selected editors is installed in /Applications.")
        return 1

    args.out.mkdir(parents=True, exist_ok=True)
    stamp = time.strftime("%Y%m%dT%H%M%S")
    # Short base path: Electron editors put a Unix socket in the profile dir, and
    # macOS limits socket paths to ~104 bytes.
    work = Path(tempfile.mkdtemp(prefix="bench-editors-", dir="/tmp"))
    machine = machine_label()
    results: list[Result] = []
    try:
        global WINWAIT
        WINWAIT = build_winwait(work)
        project = work / "project"
        subprocess.run(
            ["git", "clone", "--quiet", "--depth", "1", f"file://{ROOT}", str(project)],
            check=True,
        )
        log(f"Machine: {machine}")
        log(f"Project: shallow clone of {ROOT.name} in {project}")
        for ed in editors:
            log(f"==> {ed.name}")
            results.append(bench_editor(ed, args, work, project))
    finally:
        shutil.rmtree(work, ignore_errors=True)

    md = markdown(results, args, machine)
    (args.out / f"editors-{stamp}.md").write_text(md)
    (args.out / f"editors-{stamp}.json").write_text(
        json.dumps(
            {"machine": machine, "args": {k: str(v) for k, v in vars(args).items()},
             "results": [asdict(r) for r in results]},
            indent=2,
        )
    )
    sys.stdout.write(md)
    log(f"Wrote {args.out / f'editors-{stamp}.md'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
