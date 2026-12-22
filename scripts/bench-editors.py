#!/usr/bin/env python3
"""Compare startup time, memory, and idle CPU of installed code editors (macOS and Linux).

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
    python3 -I scripts/bench-editors.py --attach "CresoEdit,Zed" --scenario "Empty window"

Attach mode only samples running apps. It never launches or quits an editor.

On Linux (Hyprland), scripts/bench-editors-linux.py does the platform work: editors open on the
hidden workspace `special:bench`, memory is PSS instead of the macOS footprint, and `--app
"Name=/path/to/binary"` (repeatable) points at an editor outside the usual install folders.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import platform
import plistlib
import runpy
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


def footprint_mib(pids: list[int]) -> float | None:
    if not pids:
        return None
    try:
        sizes = physical_footprints(set(pids), require_success=True)
        if any(type(sizes.get(pid)) is not int or sizes[pid] <= 0 for pid in pids):
            return None
        return sum(sizes[pid] for pid in pids) / 2**20
    except (subprocess.TimeoutExpired, ValueError, OSError, RuntimeError, KeyError, TypeError):
        return None


def parse_cpu_time(value: str) -> float:
    days, sep, clock = value.partition("-")
    total = int(days) * 86400 if sep else 0
    for column, scale in zip(reversed((clock if sep else value).split(":")), (1, 60, 3600)):
        total += float(column) * scale
    return total


def cpu_seconds(pids: list[int]) -> float:
    out = subprocess.run(
        ["ps", "-o", "time=", "-p", ",".join(map(str, pids))], capture_output=True, text=True
    )
    return sum(parse_cpu_time(value) for value in out.stdout.split())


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
        try:
            ok = wait_for_window(proc, args.timeout)
            elapsed = int((time.monotonic() - start) * 1000)
            if not ok:
                res.error = f"no window within {args.timeout}s (run {i})"
                log(f"  ! {ed.name}: {res.error}")
                return res
            if i == 0:
                log(f"  warm-up: {elapsed} ms (discarded)")
                time.sleep(args.warmup_settle)
            else:
                res.startup_ms.append(elapsed)
                log(f"  startup {i}/{args.runs}: {elapsed} ms")
        finally:
            stop_all(proc)

    for i in range(args.mem_runs):
        proc = launch()
        try:
            if not wait_for_window(proc, args.timeout):
                res.error = "no window during memory run"
                return res
            time.sleep(args.settle)
            pids = [p for p in tree(proc.pid) if alive(p)]
            res.processes.append(len(pids))
            res.rss_mib.append(round(rss_mib(pids), 1))
            footprint = footprint_mib(pids)
            if footprint is not None:
                res.footprint_mib.append(round(footprint, 1))
            memory = f"{footprint:.1f} MiB" if footprint is not None else "unavailable"
            before = cpu_seconds(pids)
            time.sleep(args.idle)
            pids = [p for p in tree(proc.pid) if alive(p)]
            res.idle_cpu.append(round(max(0.0, cpu_seconds(pids) - before) / args.idle * 100, 1))
            log(
                f"  memory {i + 1}/{args.mem_runs}: {memory} footprint, "
                f"{res.rss_mib[-1]} MiB RSS, {res.processes[-1]} processes, "
                f"{res.idle_cpu[-1]}% idle CPU"
            )
        finally:
            stop_all(proc)
    if args.mem_runs and not res.footprint_mib:
        res.error = "no complete footprint samples"
    return res


def med(values: list[float]) -> str:
    return f"{statistics.median(values):,.0f}" if values else "-"


def med1(values: list[float]) -> str:
    return f"{statistics.median(values):.1f}" if values else "-"


def markdown(
    results: list[Result], args: argparse.Namespace, machine: str, memory: str = "Memory footprint"
) -> str:
    lines = [
        f"Editor comparison - {time.strftime('%Y-%m-%d')}, {machine}",
        "",
        f"| Editor | Version | Startup (median) | {memory} | RSS | Processes | Idle CPU | App size |",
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


@dataclass(frozen=True)
class Process:
    pid: int
    parent: int
    started: str
    executable: str
    cpu_seconds: float

    @property
    def identity(self) -> tuple[int, str, str]:
        return self.pid, self.started, self.executable


def process_snapshot() -> dict[int, Process]:
    out = subprocess.run(
        ["ps", "-axww", "-o", "pid=,ppid=,lstart=,time=,comm="],
        capture_output=True, text=True, check=True,
    )
    processes = {}
    for line in out.stdout.splitlines():
        fields = line.split(maxsplit=8)
        if len(fields) == 9:
            pid, parent, *started, cpu, executable = fields
            processes[int(pid)] = Process(
                int(pid), int(parent), " ".join(started), executable, parse_cpu_time(cpu)
            )
    return processes


def editor_processes(
    processes: dict[int, Process], app: Path, exe: Path
) -> tuple[set[int], list[Process]]:
    roots = {p.pid for p in processes.values() if p.executable == str(exe)}
    if not roots:
        return roots, []
    children: dict[int, list[int]] = {}
    for proc in processes.values():
        children.setdefault(proc.parent, []).append(proc.pid)
    detached = [
        p.pid for p in processes.values()
        if p.parent == 1 and p.executable.startswith(f"{app}/Contents/")
    ]
    pending = list(roots) + detached
    members: set[int] = set()
    while pending:
        pid = pending.pop()
        if pid not in members:
            members.add(pid)
            pending.extend(children.get(pid, []))
    return roots, [processes[pid] for pid in sorted(members)]


def physical_footprints(pids: set[int], *, require_success: bool = False) -> dict[int, int]:
    if not pids:
        return {}
    with tempfile.TemporaryDirectory(prefix="bench-footprint-") as work:
        path = Path(work) / "footprint.json"
        args = ["footprint", "--noCategories", "-f", "bytes", "-j", str(path)]
        for pid in sorted(pids):
            args.extend(["-p", str(pid)])
        out = subprocess.run(args, capture_output=True, text=True, timeout=30)
        if (require_success and out.returncode) or not path.is_file():
            raise RuntimeError((out.stderr or "").strip() or "footprint failed or produced no JSON")
        # A process can exit during sampling while the remaining PIDs still produce data.
        data = json.loads(path.read_text())
    return {
        proc["pid"]: proc["auxiliary"]["phys_footprint"]
        for proc in data["processes"]
        if "phys_footprint" in proc.get("auxiliary", {})
    }


def attach_sample(
    roots: set[int],
    before: list[Process],
    after: list[Process],
    footprints: dict[int, int],
    elapsed: float,
) -> dict:
    after_by_identity = {proc.identity: proc for proc in after}
    after_by_pid = {proc.pid: proc for proc in after}
    processes = [
        {
            "pid": proc.pid,
            "name": Path(proc.executable).name,
            "is_editor_executable": proc.pid in roots,
            "footprint_bytes": (
                footprints.get(proc.pid)
                if after_by_pid.get(proc.pid, proc).identity == proc.identity else None
            ),
        }
        for proc in before
    ]
    sizes = [proc["footprint_bytes"] for proc in processes]
    same_processes = {proc.identity for proc in before} == after_by_identity.keys()
    complete = bool(before) and all(size is not None for size in sizes)
    return {
        "processes": processes,
        "footprint_bytes": sum(sizes) if complete else None,
        "cpu_window_seconds": elapsed,
        "idle_cpu_percent": (
            100 * sum(after_by_identity[p.identity].cpu_seconds - p.cpu_seconds for p in before)
            / elapsed
            if before and same_processes else None
        ),
    }


def attach_markdown(results: list[dict], scenario: str, machine: str, idle: float) -> str:
    lines = [
        f"Running editor comparison - {time.strftime('%Y-%m-%d')}, {machine}",
        "",
        f"Scenario (operator supplied): {scenario}",
        "",
        "| Editor | Version | Physical footprint (median) | Complete samples | Idle CPU (median) |",
        "| --- | --- | ---: | ---: | ---: |",
    ]
    for result in results:
        samples = result["samples"]
        memory = [s["footprint_bytes"] / 2**20 for s in samples if s["footprint_bytes"] is not None]
        cpu = [s["idle_cpu_percent"] for s in samples if s["idle_cpu_percent"] is not None]
        lines.append(
            f"| {result['name']} | {result['version']} | {med1(memory)} "
            f"| {len(memory)}/{len(samples)} | {med1(cpu)} |"
        )
    lines.extend([
        "",
        f"Memory is the sum of per-process physical footprints in MiB. CPU is in percent "
        f"(100 = one core), measured over {idle:g} s per sample when process membership is stable. "
        "Three samples are scheduled 20 s apart.",
    ])
    for result in results:
        lines.extend(["", f"### {result['name']}", ""])
        for index, sample in enumerate(result["samples"], 1):
            processes = sample["processes"]
            lines.append(f"- Sample {index}" + ("" if processes else " — no running instance found"))
            for proc in processes:
                size = proc["footprint_bytes"]
                label = f"{size / 2**20:.1f} MiB" if size is not None else "unavailable"
                lines.append(f"  - {proc['name']} (PID {proc['pid']}) — {label}")
    return "\n".join(lines) + "\n"


def bench_running(editors: list[Editor], args: argparse.Namespace, stamp: str) -> int:
    bundles = [APPS / ed.app for ed in editors]
    info = [bundle_info(app) for app in bundles]
    results = [
        {"name": ed.name, "version": version, "samples": []}
        for ed, (_, version) in zip(editors, info)
    ]
    targets = [(app, exe) for app, (exe, _) in zip(bundles, info)]
    machine = machine_label()
    first = time.monotonic()
    for index in range(3):
        time.sleep(max(0, first + index * 20 - time.monotonic()))
        log(f"Sampling running editors ({index + 1}/3)")
        before = process_snapshot()
        start = time.monotonic()
        groups = [editor_processes(before, app, exe) for app, exe in targets]
        try:
            footprints = physical_footprints({proc.pid for _, group in groups for proc in group})
        except (OSError, RuntimeError, subprocess.TimeoutExpired, ValueError) as error:
            log(f"Footprint unavailable: {error}")
            footprints = {}
        time.sleep(max(0, start + args.idle - time.monotonic()))
        after = process_snapshot()
        elapsed = time.monotonic() - start
        for result, (app, exe), (roots, group) in zip(results, targets, groups):
            _, current = editor_processes(after, app, exe)
            result["samples"].append(attach_sample(roots, group, current, footprints, elapsed))
    report = attach_markdown(results, args.scenario, machine, args.idle)
    path = args.out / f"attach-{stamp}"
    path.with_suffix(".md").write_text(report)
    path.with_suffix(".json").write_text(json.dumps({
        "machine": machine,
        "scenario": args.scenario,
        "sample_interval_seconds": 20,
        "idle_seconds": args.idle,
        "results": results,
    }, indent=2) + "\n")
    sys.stdout.write(report)
    log(f"Wrote {path}.md and {path}.json")
    return int(any(
        not any(s["footprint_bytes"] is not None for s in r["samples"]) for r in results
    ))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--mem-runs", type=int, default=3)
    parser.add_argument("--settle", type=float, default=30)
    parser.add_argument("--idle", type=float, default=10)
    parser.add_argument("--warmup-settle", type=float, default=10)
    parser.add_argument("--timeout", type=float, default=60)
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument("--only", default="", help="comma-separated editor names")
    selection.add_argument("--attach", help="measure running editors by comma-separated name")
    parser.add_argument("--scenario", default="Current sessions", help="label for an attach report")
    parser.add_argument("--include-cresoedit", action="store_true")
    parser.add_argument("--out", type=Path, default=ROOT / "target" / "bench")
    parser.add_argument("--app", action="append", default=[], metavar="NAME=PATH",
                        help="Linux: editor executable to use (repeatable)")
    args = parser.parse_args()
    if not math.isfinite(args.idle) or args.idle <= 0:
        parser.error("--idle must be finite and greater than zero")

    if sys.platform == "linux":
        return linux_main(args, parser)
    if sys.platform != "darwin":
        log("ERROR: bench-editors.py supports macOS and Linux (Hyprland).")
        return 1

    editors = EDITORS + ([CRESOEDIT] if args.include_cresoedit or args.attach else [])
    names = args.attach if args.attach is not None else args.only
    if args.attach is not None:
        if not 0 < args.idle <= 20:
            parser.error("--attach requires --idle to be greater than 0 and at most 20")
        requested = {name.strip().lower() for name in names.split(",")}
        installed = {
            name.lower() for editor in editors if (APPS / editor.app).is_dir()
            for name in (editor.name, editor.app)
        }
        if requested - installed:
            parser.error("editor names unavailable in /Applications: " + ", ".join(sorted(requested - installed)))
    if names:
        wanted = {n.strip().lower() for n in names.split(",")}
        editors = [e for e in editors if e.name.lower() in wanted or e.app.lower() in wanted]
    editors = [e for e in editors if (APPS / e.app).is_dir()]
    if not editors:
        log("ERROR: none of the selected editors is installed in /Applications.")
        return 1

    args.out.mkdir(parents=True, exist_ok=True)
    stamp = time.strftime("%Y%m%dT%H%M%S")
    if args.attach:
        try:
            return bench_running(editors, args, stamp)
        except (OSError, subprocess.CalledProcessError) as error:
            log(f"Could not sample running editors: {error}")
            return 1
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
    return int(any(r.error for r in results))


def load_linux() -> dict:
    return runpy.run_path(
        str(ROOT / "scripts" / "bench-editors-linux.py"),
        init_globals={"Result": Result, "log": log, "med": med, "med1": med1},
    )


def linux_main(args: argparse.Namespace, parser: argparse.ArgumentParser) -> int:
    linux = load_linux()
    if not linux["hyprland_available"]():
        log("ERROR: on Linux the editor bench needs Hyprland (hyprctl), so that test windows stay "
            "on a hidden workspace.")
        return 1
    try:
        overrides = linux["parse_app_overrides"](args.app)
    except ValueError as error:
        parser.error(str(error))
    editors = linux["default_editors"]()
    if args.include_cresoedit or args.attach:
        editors.append(linux["CRESOEDIT"])
    editors = linux["select_editors"](editors, overrides)
    names = args.attach if args.attach is not None else args.only
    if names:
        wanted = {n.strip().lower() for n in names.split(",")}
        missing = wanted - {e.name.lower() for e in editors}
        if missing:
            parser.error("editors not found (install them or pass --app NAME=PATH): "
                         + ", ".join(sorted(missing)))
        editors = [e for e in editors if e.name.lower() in wanted]
    if not editors:
        log("ERROR: no editor found. Pass --app NAME=PATH.")
        return 1
    if args.attach is not None and not 0 < args.idle <= 20:
        parser.error("--attach requires --idle to be greater than 0 and at most 20")

    args.out.mkdir(parents=True, exist_ok=True)
    stamp = time.strftime("%Y%m%dT%H%M%S")
    machine = linux["machine_label"]()
    if args.attach:
        report, data = linux["attach"](editors, args, machine)
        path = args.out / f"attach-{stamp}"
        path.with_suffix(".md").write_text(report)
        path.with_suffix(".json").write_text(json.dumps(data, indent=2) + "\n")
        sys.stdout.write(report)
        log(f"Wrote {path}.md and {path}.json")
        return int(any(all(s["pss_mib"] is None for s in r["samples"]) for r in data["results"]))

    work = Path(tempfile.mkdtemp(prefix="bench-editors-", dir="/tmp"))
    results: list[Result] = []
    try:
        project = work / "project"
        subprocess.run(
            ["git", "clone", "--quiet", "--depth", "1", f"file://{ROOT}", str(project)],
            check=True,
        )
        log(f"Machine: {machine}")
        log(f"Project: shallow clone of {ROOT.name} in {project}")
        for ed in editors:
            log(f"==> {ed.name} ({ed.exe})")
            results.append(linux["bench_editor"](ed, args, work, project, OPEN_FILE))
    finally:
        shutil.rmtree(work, ignore_errors=True)
    md = markdown(results, args, machine, memory="Memory (PSS)")
    md += ("\nOn Linux, memory is the summed PSS of the process tree (shared pages split between "
           "the processes). Windows open on a hidden Hyprland workspace.\n")
    (args.out / f"editors-{stamp}.md").write_text(md)
    (args.out / f"editors-{stamp}.json").write_text(json.dumps(
        {"machine": machine, "memory": "pss",
         "args": {k: str(v) for k, v in vars(args).items()},
         "results": [asdict(r) for r in results]},
        indent=2,
    ))
    sys.stdout.write(md)
    log(f"Wrote {args.out / f'editors-{stamp}.md'}")
    return int(any(r.error for r in results))


if __name__ == "__main__":
    sys.exit(main())
