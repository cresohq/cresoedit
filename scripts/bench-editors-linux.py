"""Linux backend of bench-editors.py (loaded with runpy; do not run directly).

Every launched editor gets a unique marker in its environment and a unique profile folder. A
process counts as that editor when its environment carries the marker or its command line names
the profile folder (Chromium overwrites its environment block for process titles, but passes
`--user-data-dir` to every helper), and so do their children. This also catches helpers that detach
from the launching process (Electron zygotes, a CLI that forks the real app). Only these processes
are ever stopped. Each launch uses throwaway XDG
folders and its own runtime directory, so an editor that is already open (also CresoEdit itself)
neither receives the window nor is touched.

Windows open on the hidden Hyprland workspace `special:bench`, never on a visible one. Other
compositors are not supported yet: there is no portable way to see another app's windows there.

Memory is the summed PSS of the process tree (`/proc/<pid>/smaps_rollup`): shared pages are split
between the processes that map them, which makes it the closest Linux match to the macOS physical
footprint. RSS is reported as well.

The bench script passes in `Result`, `log`, `med`, and `med1` with `init_globals`.
"""

from __future__ import annotations

import json
import os
import re
import shlex
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import uuid
from dataclasses import asdict, dataclass
from pathlib import Path

WORKSPACE = "special:bench"
MARKER = "CRESO_BENCH_MARKER"
SYSTEM_BIN = {Path("/usr/bin"), Path("/usr/local/bin"), Path("/bin"), Path("/usr/sbin")}


@dataclass
class LinuxEditor:
    name: str
    kind: str  # "electron", "zed", "sublime", "native"
    candidates: tuple[str, ...]  # absolute paths (with ~) or names on PATH
    exe: Path | None = None


def default_editors() -> list[LinuxEditor]:
    return [
        LinuxEditor("Visual Studio Code", "electron", (
            "/opt/visual-studio-code/code", "/usr/share/code/code", "~/.local/share/code/code",
        )),
        LinuxEditor("Cursor", "electron", ("/opt/cursor/cursor", "/opt/Cursor/cursor", "cursor")),
        LinuxEditor("Zed", "zed", (
            "/usr/lib/zed/zed-editor", "~/.local/zed.app/libexec/zed-editor",
        )),
        LinuxEditor("Sublime Text", "sublime", ("/opt/sublime_text/sublime_text",)),
    ]


CRESOEDIT = LinuxEditor("CresoEdit", "native", ("cresoedit",))


def resolve(candidate: str) -> Path | None:
    if "/" not in candidate:
        found = shutil.which(candidate)
        return Path(found) if found else None
    path = Path(candidate).expanduser()
    return path if path.is_file() and os.access(path, os.X_OK) else None


def parse_app_overrides(values: list[str]) -> dict[str, Path]:
    """`--app "Zed=/path/to/zed-editor"` (repeatable): name (case-insensitive) to executable."""
    overrides = {}
    for value in values:
        name, sep, path = value.partition("=")
        if not sep or not name.strip() or not path.strip():
            raise ValueError(f"--app expects NAME=PATH, got {value!r}")
        overrides[name.strip().lower()] = Path(path.strip()).expanduser()
    return overrides


KINDS = {"code": "electron", "cursor": "electron", "zed": "zed", "sublime": "sublime"}


def select_editors(editors: list[LinuxEditor], overrides: dict[str, Path]) -> list[LinuxEditor]:
    """Fills in each editor's executable; overrides win and may add editors not in the list."""
    known = {editor.name.lower(): editor for editor in editors}
    for name, path in overrides.items():
        if name not in known:
            kind = next((k for key, k in KINDS.items() if key in name), "native")
            known[name] = LinuxEditor(name.title() if name.islower() else name, kind, ())
        known[name].exe = path
    for editor in known.values():
        if editor.exe is None:
            editor.exe = next((p for p in map(resolve, editor.candidates) if p), None)
    return [editor for editor in known.values() if editor.exe is not None]


# --- /proc ---------------------------------------------------------------------------------

def parse_stat(text: str) -> tuple[int, int]:
    """(parent pid, utime + stime in clock ticks) from `/proc/<pid>/stat`."""
    fields = text.rsplit(")", 1)[1].split()
    return int(fields[1]), int(fields[11]) + int(fields[12])


def parse_smaps_rollup(text: str) -> tuple[int, int]:
    """(PSS, RSS) in KiB from `/proc/<pid>/smaps_rollup`."""
    values = {"Pss:": 0, "Rss:": 0}
    for line in text.splitlines():
        key, _, rest = line.partition(" ")
        if key in values:
            values[key] = int(rest.split()[0])
    return values["Pss:"], values["Rss:"]


def has_marker(environ: bytes, marker: str) -> bool:
    return f"{MARKER}={marker}".encode() in environ.split(b"\0")


def read(path: str, binary: bool = False):
    try:
        with open(path, "rb" if binary else "r") as handle:
            return handle.read()
    except OSError:
        return None


def belongs(environ: bytes | None, cmdline: bytes | None, marker: str, folder: str) -> bool:
    if environ and has_marker(environ, marker):
        return True
    # The trailing slash keeps `…/Zed-s1` from matching `…/Zed-s10/…`.
    return bool(cmdline) and f"{folder}/".encode() in cmdline


def with_children(members: set[int], parents: dict[int, int]) -> set[int]:
    result, changed = set(members), True
    while changed:
        changed = False
        for pid, parent in parents.items():
            if parent in result and pid not in result:
                result.add(pid)
                changed = True
    return result


def marked_pids(marker: str, folder: Path) -> list[int]:
    """Processes of one launch: marker in the environment or profile folder on the command line."""
    members, parents = set(), {}
    for entry in os.listdir("/proc"):
        if not entry.isdigit():
            continue
        pid = int(entry)
        stat = read(f"/proc/{entry}/stat")
        if stat is None:
            continue
        parents[pid] = parse_stat(stat)[0]
        environ = read(f"/proc/{entry}/environ", binary=True)
        cmdline = read(f"/proc/{entry}/cmdline", binary=True)
        if belongs(environ, cmdline, marker, str(folder)):
            members.add(pid)
    return sorted(with_children(members, parents)) if members else []


def memory_mib(pids: list[int]) -> tuple[float, float]:
    pss = rss = 0
    for pid in pids:
        text = read(f"/proc/{pid}/smaps_rollup")
        if text:
            p, r = parse_smaps_rollup(text)
            pss, rss = pss + p, rss + r
    return pss / 1024, rss / 1024


def cpu_ticks(pids: list[int]) -> dict[int, int]:
    ticks = {}
    for pid in pids:
        text = read(f"/proc/{pid}/stat")
        if text:
            ticks[pid] = parse_stat(text)[1]
    return ticks


def idle_cpu_percent(before: dict[int, int], after: dict[int, int], seconds: float) -> float:
    used = sum(after[pid] - before[pid] for pid in after if pid in before)
    return max(0.0, used / os.sysconf("SC_CLK_TCK") / seconds * 100)


# --- Hyprland ------------------------------------------------------------------------------

def hyprland_available() -> bool:
    return bool(os.environ.get("HYPRLAND_INSTANCE_SIGNATURE")) and shutil.which("hyprctl") is not None


def clients() -> list[dict]:
    out = subprocess.run(["hyprctl", "clients", "-j"], capture_output=True, text=True, check=True)
    return json.loads(out.stdout)


def exec_dispatch(command: list[str]) -> str:
    """The Lua dispatch that runs `command` silently on the hidden bench workspace."""
    line = shlex.join(command)
    if '"' in line or "\\" in line or "\n" in line:
        raise ValueError(f"cannot pass this command to Hyprland: {line}")
    return f'hl.dsp.exec_cmd("{line}", {{ workspace = "{WORKSPACE} silent" }})'


def close_dispatch(address: str) -> str:
    if not re.fullmatch(r"0x[0-9a-f]+", address):
        raise ValueError(f"unexpected window address {address!r}")
    return f'hl.dsp.window.close({{ window = "address:{address}" }})'


# --- one editor ----------------------------------------------------------------------------

def app_dir(exe: Path) -> Path:
    """The folder an editor ships in, for its size: its own folder, or the parent of bin/libexec."""
    real = exe.resolve()
    if real.parent in SYSTEM_BIN:
        return real
    folder = real.parent
    return folder.parent if folder.name in ("bin", "libexec") else folder


def size_mib(path: Path) -> float:
    if path.is_file():
        return path.stat().st_size / 2**20
    out = subprocess.run(["du", "-sk", str(path)], capture_output=True, text=True)
    return int(out.stdout.split()[0]) / 1024 if out.returncode == 0 else 0.0


def version(editor: LinuxEditor) -> str:
    exe = editor.exe.resolve()
    if editor.kind == "electron":
        package = exe.parent / "resources" / "app" / "package.json"
        if package.is_file():
            return str(json.loads(package.read_text()).get("version", "?"))
    probes = {"zed": [exe.parent.parent / "bin" / "zed", "--version"], "native": [exe, "--version"]}
    probe = probes.get(editor.kind)
    if probe and Path(probe[0]).is_file():
        # Isolated and without a display: an old build that does not know `--version` can neither
        # hand the call to a running instance nor open a window.
        with tempfile.TemporaryDirectory(prefix="bench-version-") as folder:
            env = {**os.environ, **make_profile(Path(folder), "native"), MARKER: uuid.uuid4().hex}
            env.pop("WAYLAND_DISPLAY", None)
            env.pop("DISPLAY", None)
            try:
                out = subprocess.run([str(part) for part in probe], capture_output=True, text=True,
                                     timeout=10, env=env, stdin=subprocess.DEVNULL)
            except (OSError, subprocess.TimeoutExpired):
                out = None
            finally:
                for pid in marked_pids(env[MARKER], Path(folder)):
                    try:
                        os.kill(pid, 9)
                    except OSError:
                        pass
        if out is None:
            return "?"
        match = re.search(r"\d+\.\d+(\.\d+)?", out.stdout)
        if match:
            return match.group(0)
    return "?"


def make_profile(base: Path, kind: str) -> dict[str, str]:
    """Throwaway XDG folders and editor settings; returns the environment for the launch."""
    for sub in ("config", "data", "state", "cache", "runtime", "user-data", "extensions"):
        (base / sub).mkdir(parents=True, exist_ok=True)
    os.chmod(base / "runtime", 0o700)
    if kind == "native":
        # CresoEdit: skip the first-run setup, so the window shows the project like other editors.
        (base / "config" / "cresoedit").mkdir(exist_ok=True)
        (base / "config" / "cresoedit" / "config.toml").write_text(SETUP_DONE)
    if kind == "zed":
        (base / "config" / "zed").mkdir(exist_ok=True)
        (base / "config" / "zed" / "settings.json").write_text(json.dumps({
            "auto_update": False, "telemetry": {"diagnostics": False, "metrics": False},
        }))
    if kind == "electron":
        (base / "user-data" / "User").mkdir(exist_ok=True)
        (base / "user-data" / "User" / "settings.json").write_text(json.dumps({
            "update.mode": "none", "telemetry.telemetryLevel": "off", "workbench.startupEditor": "none",
        }))
    real_runtime = os.environ.get("XDG_RUNTIME_DIR", "")
    wayland = os.environ.get("WAYLAND_DISPLAY", "")
    env = {
        "XDG_CONFIG_HOME": str(base / "config"),
        "XDG_DATA_HOME": str(base / "data"),
        "XDG_STATE_HOME": str(base / "state"),
        "XDG_CACHE_HOME": str(base / "cache"),
        "XDG_RUNTIME_DIR": str(base / "runtime"),
    }
    if wayland:
        # The compositor socket stays reachable although the runtime folder moved.
        env["WAYLAND_DISPLAY"] = wayland if wayland.startswith("/") else f"{real_runtime}/{wayland}"
    return env


def launch_command(editor: LinuxEditor, base: Path, project: Path, open_file: str) -> list[str]:
    target = [str(project), str(project / open_file)]
    exe = str(editor.exe)
    if editor.kind == "electron":
        return [
            exe, f"--user-data-dir={base / 'user-data'}", f"--extensions-dir={base / 'extensions'}",
            "--disable-extensions", "--skip-welcome", "--skip-release-notes",
            "--disable-workspace-trust", "--new-window", "--ozone-platform-hint=auto", *target,
        ]
    if editor.kind == "sublime":
        return [exe, "--safe-mode", *target]
    return [exe, *target]


def stop(marker: str, folder: Path) -> None:
    pids = marked_pids(marker, folder)
    for client in clients():
        if client.get("pid") in pids:
            subprocess.run(["hyprctl", "dispatch", close_dispatch(client["address"])], capture_output=True)
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline and marked_pids(marker, folder):
        time.sleep(0.2)
    for sig in (15, 9):
        for pid in marked_pids(marker, folder):
            try:
                os.kill(pid, sig)
            except OSError:
                pass
        time.sleep(1.0)


def launch(editor: LinuxEditor, base: Path, project: Path, open_file: str) -> tuple[str, float]:
    marker = uuid.uuid4().hex
    env = {**make_profile(base, editor.kind), MARKER: marker}
    command = ["env", *(f"{k}={v}" for k, v in env.items())]
    command += launch_command(editor, base, project, open_file)
    start = time.monotonic()
    subprocess.run(["hyprctl", "dispatch", exec_dispatch(command)], capture_output=True, check=True)
    return marker, start


def wait_for_window(marker: str, folder: Path, start: float, timeout: float) -> float | None:
    """Milliseconds from launch until a window of a marked process is mapped."""
    while time.monotonic() - start < timeout:
        pids = set(marked_pids(marker, folder))
        if pids and any(client.get("pid") in pids for client in clients()):
            return (time.monotonic() - start) * 1000
        time.sleep(0.01)
    return None


def bench_editor(editor: LinuxEditor, args, work: Path, project: Path, open_file: str):
    res = Result(editor.name, version(editor), round(size_mib(app_dir(editor.exe)), 1))
    for i in range(args.runs + 1):
        base = work / "p" / f"{editor.name.replace(' ', '')[:12]}-s{i}"
        marker, start = launch(editor, base, project, open_file)
        try:
            elapsed = wait_for_window(marker, base, start, args.timeout)
            if elapsed is None:
                res.error = f"no window within {args.timeout}s (run {i})"
                log(f"  ! {editor.name}: {res.error}")
                return res
            if i == 0:
                log(f"  warm-up: {elapsed:.0f} ms (discarded)")
                time.sleep(args.warmup_settle)
            else:
                res.startup_ms.append(int(elapsed))
                log(f"  startup {i}/{args.runs}: {elapsed:.0f} ms")
        finally:
            stop(marker, base)
            shutil.rmtree(base, ignore_errors=True)
    for i in range(args.mem_runs):
        base = work / "p" / f"{editor.name.replace(' ', '')[:12]}-m{i}"
        marker, start = launch(editor, base, project, open_file)
        try:
            if wait_for_window(marker, base, start, args.timeout) is None:
                res.error = "no window during memory run"
                return res
            time.sleep(args.settle)
            pids = marked_pids(marker, base)
            pss, rss = memory_mib(pids)
            res.processes.append(len(pids))
            res.footprint_mib.append(round(pss, 1))
            res.rss_mib.append(round(rss, 1))
            before = cpu_ticks(pids)
            time.sleep(args.idle)
            res.idle_cpu.append(round(idle_cpu_percent(before, cpu_ticks(marked_pids(marker, base)), args.idle), 1))
            log(
                f"  memory {i + 1}/{args.mem_runs}: {res.footprint_mib[-1]} MiB PSS, "
                f"{res.rss_mib[-1]} MiB RSS, {res.processes[-1]} processes, {res.idle_cpu[-1]}% idle CPU"
            )
        finally:
            stop(marker, base)
            shutil.rmtree(base, ignore_errors=True)
    return res


# --- attach mode ---------------------------------------------------------------------------

def process_table() -> dict[int, tuple[int, str, int]]:
    """pid -> (parent, resolved executable, CPU ticks) for this user's processes."""
    table = {}
    for entry in os.listdir("/proc"):
        if not entry.isdigit():
            continue
        stat = read(f"/proc/{entry}/stat")
        try:
            exe = os.readlink(f"/proc/{entry}/exe")
        except OSError:
            continue
        if stat:
            parent, ticks = parse_stat(stat)
            table[int(entry)] = (parent, exe, ticks)
    return table


def running_tree(table: dict[int, tuple[int, str, int]], exe: Path) -> list[int]:
    """Processes of a running editor: its executable (or anything in its app folder) plus children."""
    real = exe.resolve()
    folder = app_dir(exe)
    roots = {
        pid for pid, (_, path, _) in table.items()
        if path == str(real) or (folder != real and path.startswith(f"{folder}/"))
    }
    members, changed = set(roots), True
    while changed:
        changed = False
        for pid, (parent, _, _) in table.items():
            if parent in members and pid not in members:
                members.add(pid)
                changed = True
    return sorted(members)


def attach(editors: list[LinuxEditor], args, machine: str) -> tuple[str, dict]:
    results = []
    for editor in editors:
        samples = []
        for index in range(3):
            if index:
                time.sleep(max(0.0, 20 - args.idle))
            table = process_table()
            pids = running_tree(table, editor.exe)
            pss, rss = memory_mib(pids)
            before = cpu_ticks(pids)
            time.sleep(args.idle)
            samples.append({
                "pids": pids,
                "pss_mib": round(pss, 1) if pids else None,
                "rss_mib": round(rss, 1) if pids else None,
                "idle_cpu_percent": round(idle_cpu_percent(before, cpu_ticks(pids), args.idle), 1) if pids else None,
            })
            log(f"{editor.name} sample {index + 1}/3: {len(pids)} processes, {pss:.1f} MiB PSS")
        results.append({"name": editor.name, "version": version(editor), "samples": samples})
    lines = [
        f"Running editor comparison - {time.strftime('%Y-%m-%d')}, {machine}", "",
        f"Scenario (operator supplied): {args.scenario}", "",
        "| Editor | Version | Memory (PSS, median) | RSS (median) | Samples | Idle CPU (median) |",
        "| --- | --- | ---: | ---: | ---: | ---: |",
    ]
    for result in results:
        found = [s for s in result["samples"] if s["pss_mib"] is not None]
        lines.append(
            f"| {result['name']} | {result['version']} | {med1([s['pss_mib'] for s in found])} MiB "
            f"| {med1([s['rss_mib'] for s in found])} MiB | {len(found)}/3 "
            f"| {med1([s['idle_cpu_percent'] for s in found])} % |"
        )
    lines += ["", f"PSS and RSS of each running editor's process tree in MiB; idle CPU over {args.idle:g} s "
              "per sample (100 % = one core). Samples are 20 s apart."]
    return "\n".join(lines) + "\n", {"machine": machine, "scenario": args.scenario, "results": results}


def machine_label() -> str:
    cpu = "unknown CPU"
    for line in (read("/proc/cpuinfo") or "").splitlines():
        if line.startswith("model name"):
            cpu = line.split(":", 1)[1].strip()
            break
    mem_kib = 0
    for line in (read("/proc/meminfo") or "").splitlines():
        if line.startswith("MemTotal:"):
            mem_kib = int(line.split()[1])
    os_name = "Linux"
    for line in (read("/etc/os-release") or "").splitlines():
        if line.startswith("PRETTY_NAME="):
            os_name = line.split("=", 1)[1].strip('"')
    return f"{cpu}, {round(mem_kib / 2**20)} GB RAM, {os_name}, Hyprland"


def main(args, parser) -> int:
    """The Linux run of `bench-editors.py` (Result, log, markdown, ROOT, OPEN_FILE come from it)."""
    linux = globals()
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
