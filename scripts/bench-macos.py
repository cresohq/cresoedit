#!/usr/bin/env python3
"""Measures the memory of two CresoEdit builds against each other on macOS and prints a table.

    python3 -I scripts/bench-macos.py BEFORE AFTER [--runs N] [--scenario NAME] [--json FILE]

BEFORE and AFTER are `cresoedit` programs, best release builds. Memory is the physical footprint of
the app's process, the value of Activity Monitor. Every launch gets a throwaway home folder and an
invisible window that never takes the focus, also while the screen is locked
(scripts/macos-bench/driver.m). It needs the Xcode command line tools. See docs/performance.md.
"""

from __future__ import annotations

import argparse
import ctypes
import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from importlib import util
from pathlib import Path

sys.dont_write_bytecode = True  # no scripts/__pycache__ in the checkout
ROOT = Path(__file__).resolve().parent.parent
DRIVER = ROOT / "scripts" / "macos-bench" / "driver.m"


def load(name: str):
    """A script next to this one as a module (`python3 -I` has no import path for them)."""
    spec = util.spec_from_file_location(name.replace("-", "_"), Path(__file__).with_name(f"{name}.py"))
    module = util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


bench = load("bench-app")
BenchError, Metric, Scenario = bench.BenchError, bench.Metric, bench.Scenario
BUILDS = bench.BUILDS

SETTLE = 14.0  # seconds from the first image until memory is read; the minimap is drawn until 10
TIMED_SETTLE = 4.0
HIDE = 8.0  # a hidden window releases its images after five seconds
LAUNCHES = 3  # at most for one measurement
LINES_PER_FRAME, CHAT_FRAMES = 6, 600  # over about 90 messages of the long chats
KEYS_PER_SECOND = 25
# What `footprint` calls each kind of memory. The driver keeps its own part (about 110 MB) until
# the app has drawn nothing for a second.
KINDS = {"heap": "MALLOC", "images": "IOSurface", "metal": "IOAccelerator",
         "driver": "Owned physical footprint (unmapped) (graphics)"}
# No network, and no agent CLIs: the app would ask each one for its version and models.
SANDBOX = """(version 1)
(allow default)
(deny network*)
(allow network* (local unix) (remote unix))
(deny file-read* process-exec (subpath "/opt/homebrew") (subpath "/usr/local"))
"""
ENVIRONMENT = {"PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "LANG": "en_US.UTF-8"}


def memory_metrics(prefix: str = "", when: str = "") -> tuple[Metric, ...]:
    return (
        Metric(f"{prefix}footprint", f"Memory{when} (footprint), MiB", 1),
        Metric(f"{prefix}editor", f"Memory of the editor alone{when}, MiB", 1),
        Metric(f"{prefix}heap", f"Heap{when}, MiB", 1),
        Metric(f"{prefix}images", f"Window images{when}, MiB", 1),
        Metric(f"{prefix}metal", f"Metal textures and buffers{when}, MiB", 1),
        Metric(f"{prefix}driver", f"Graphics driver{when}, MiB", 1),
        Metric(f"{prefix}resident", f"Resident memory with program code{when}, MiB", 1),
    )


MEMORY = (*memory_metrics(), *memory_metrics("hidden_", ", window hidden"))
CHAT = (*memory_metrics("open_", ", chat open"), *memory_metrics("scrolled_", ", scrolled through"))
START = (Metric("startup", "Start to first image, ms", 0),)
TYPING = (Metric("key_instructions", "Million instructions per typed key", 2),
          Metric("key_cpu", "CPU time per typed key, ms", 2))
SCROLLING = (Metric("frame_instructions", "Million instructions per frame", 2),
             Metric("frame_cpu", "CPU time per frame, ms", 2))
# Launches with these run one at a time. The others only read memory and can share the computer.
TIMED = (START, TYPING, SCROLLING)

# The files are those of bench-app.py, below the folder with the test files.
SCENARIOS = (
    Scenario("no-project", "No project", MEMORY),
    Scenario("repository", "This repository", MEMORY, "project/README.md"),
    Scenario("repository-chat", "This repository and a chat", MEMORY, "project/README.md"),
    Scenario("big-file", "10 MB Rust file", MEMORY, "big/big.rs"),
    Scenario("long-chat", "A long chat", CHAT, "small/plain.txt"),
    Scenario("start", "Start with this repository", START, "project/README.md"),
    Scenario("type-rust", "Typing, small Rust file", TYPING, "small/code.rs"),
    Scenario("type-repository", "Typing, file of this repository", TYPING,
             f"project/{bench.PROJECT_FILE}"),
    Scenario("scroll-chat", "Scrolling a long chat", SCROLLING, "small/plain.txt"),
)
WITH_CHATS = ("repository-chat", "long-chat", "scroll-chat")


# --- readings ------------------------------------------------------------------------------

def categories(report: dict) -> dict[str, float]:
    """MiB of each of `KINDS` from the JSON of `footprint`."""
    process, = report["processes"]
    # Swapped and compressed memory is part of "dirty".
    return {kind: sum(size["dirty"]
                      for name, size in process["categories"].items() if name.startswith(start)) / 2**20
            for kind, start in KINDS.items()}


class Usage(ctypes.Structure):
    """`struct rusage_info_v4` of <sys/resource.h>, as numbers."""

    _fields_ = [("uuid", ctypes.c_uint8 * 16), ("value", ctypes.c_uint64 * 35)]
    USER, SYSTEM, RESIDENT, FOOTPRINT, INSTRUCTIONS = 0, 1, 6, 7, 29


def manager_of(editor: int, processes: str) -> list[int]:
    """The chat manager the editor started, from the lines of `ps -o pid=,ppid=,args=`."""
    lines = [line.split(None, 2) for line in processes.splitlines()]
    return [int(line[0]) for line in lines
            if len(line) == 3 and int(line[1]) == editor and "--chat-manager" in line[2].split()]


def usage(pids: list[int]) -> dict[str, float]:
    """What these processes need together."""
    each = [process_usage(pid) for pid in pids]
    return {key: sum(one[key] for one in each) for key in each[0]}


def process_usage(pid: int) -> dict[str, float]:
    """Memory in MiB, CPU time in ms, and executed instructions in millions."""
    system = ctypes.CDLL("/usr/lib/libSystem.B.dylib")
    info, base = Usage(), (ctypes.c_uint32 * 2)()
    if system.proc_pid_rusage(pid, 4, ctypes.byref(info)) or system.mach_timebase_info(base):
        raise BenchError("the app has ended")
    ticks = info.value[Usage.USER] + info.value[Usage.SYSTEM]
    return {"footprint": info.value[Usage.FOOTPRINT] / 2**20,
            "resident": info.value[Usage.RESIDENT] / 2**20,
            "cpu": ticks * base[0] / base[1] / 1e6,
            "instructions": info.value[Usage.INSTRUCTIONS] / 1e6}


# --- the app -------------------------------------------------------------------------------

class App:
    """One launch in a home folder of its own, controlled through the driver."""

    def __init__(self, exe: Path, driver: Path, home: Path, targets: list[Path], pictures: bool = False):
        self.home = home
        address = home.parent / "socket"
        address.unlink(missing_ok=True)
        env = {**ENVIRONMENT, "HOME": str(home), "USER": os.environ.get("USER", "bench"),
               "TMPDIR": str(home.parent), "CRESO_BENCH_SOCKET": str(address), "CRESO_LOG": "error"}
        if targets:
            env["CRESO_BENCH_OPEN"] = "\n".join(map(str, targets))
        if pictures:
            env["CRESO_BENCH_PICTURES"] = "1"
        # System programs drop the variable for the driver, so the last one sets it.
        command = ["sandbox-exec", "-p", SANDBOX, "env", f"DYLD_INSERT_LIBRARIES={driver}", str(exe)]
        with (home / "app.log").open("wb") as log:
            self.process = subprocess.Popen(command, env=env, stdin=subprocess.DEVNULL,
                                            stdout=log, stderr=log, start_new_session=True)
        self.link = socket.socket(socket.AF_UNIX)
        self.link.settimeout(30)
        try:
            self.wait(lambda: self.connect(address), "the driver did not start")
        except BaseException:
            self.stop()
            raise
        self.answers = self.link.makefile("r")

    def connect(self, address: Path) -> bool:
        try:
            self.link.connect(str(address))
        except (FileNotFoundError, ConnectionRefusedError):
            return False
        return True

    def wait(self, done, message: str, seconds: float = 20) -> None:
        deadline = time.monotonic() + seconds
        while not done():
            if self.process.poll() is not None:
                raise BenchError(f"the app ended with {self.process.returncode}: {self.log()}")
            if time.monotonic() > deadline:
                raise BenchError(f"{message}: {self.log()}")
            time.sleep(0.01)

    def log(self) -> str:
        return (self.home / "app.log").read_text(errors="replace").strip()[-400:]

    def send(self, command: str) -> str:
        try:
            self.link.sendall(f"{command}\n".encode())
            answer = self.answers.readline().strip()
        except OSError as error:
            raise BenchError(f"the app does not answer ({error}): {self.log()}") from error
        if not answer or answer.startswith("error"):
            raise BenchError(f"{command}: {answer or 'the app has ended'}: {self.log()}")
        return answer

    def images(self) -> int:
        return int(self.send("state").split()[0])

    def windows(self) -> int:
        return int(self.send("state").split()[2])

    def start(self) -> float:
        """Waits for the first image. Returns the milliseconds from the start to it."""
        self.wait(lambda: self.images() > 0, "no window appeared")
        self.send("focus")
        return float(self.send("state").split()[1])

    def programs(self) -> list[int]:
        """The editor and its chat manager."""
        processes = subprocess.run(["ps", "-axo", "pid=,ppid=,args="], capture_output=True,
                                   text=True, check=True).stdout
        return [self.process.pid, *manager_of(self.process.pid, processes)]

    def memory(self, prefix: str = "") -> dict[str, float]:
        out, pids, found = self.home / "footprint.json", self.programs(), {}
        for pid in pids:
            subprocess.run(["footprint", "--json", str(out), "--pid", str(pid)],
                           stdout=subprocess.DEVNULL, check=True)
            for key, value in categories(json.loads(out.read_text())).items():
                found[key] = found.get(key, 0) + value
        now = usage(pids)
        found.update(footprint=now["footprint"], resident=now["resident"],
                     editor=process_usage(self.process.pid)["footprint"])
        return {f"{prefix}{key}": value for key, value in found.items()}

    def type(self, text: str) -> None:
        for letter in text:
            self.send(f"key {ord(letter)} 0")
            time.sleep(1 / KEYS_PER_SECOND)

    def stop(self) -> None:
        # It has a session of its own and ends by itself once the editor is gone.
        manager = self.programs()[1:] if self.process.poll() is None else []
        self.link.close()  # the driver ends the app
        try:
            self.process.wait(3)
        except subprocess.TimeoutExpired:
            pass
        try:
            os.killpg(self.process.pid, signal.SIGKILL)  # and what it had started
        except (ProcessLookupError, PermissionError):
            pass
        self.process.wait()
        for pid in manager:
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        shutil.rmtree(self.home.parent, ignore_errors=True)


# --- measurements --------------------------------------------------------------------------

def measure_memory(app: App, _file: Path | None) -> dict:
    time.sleep(SETTLE)
    got = app.memory()
    app.send("hide")
    time.sleep(HIDE)
    got |= app.memory("hidden_")
    before = app.images()
    app.send("show")
    app.send("scroll 700 400 -1")
    time.sleep(0.5)
    if app.images() == before:
        raise BenchError("the window drew nothing after it was shown again")
    return got


def per_unit(before: dict, after: dict, units: int, name: str) -> dict:
    """What each key or frame cost, with all the app did meanwhile.

    Work at rest is not taken off: the build that does more of it would look better.
    """
    return {f"{name}_{key}": (after[key] - before[key]) / units for key in ("instructions", "cpu")}


def measure_typing(app: App, file: Path) -> dict:
    original = file.read_bytes()
    try:
        time.sleep(TIMED_SETTLE)
        programs = app.programs()
        before = usage(programs)
        app.type(bench.TYPED)
        app.wait(lambda: bench.typed_arrived(file, original), "the typed text did not arrive in the file")
        time.sleep(0.5)
        return per_unit(before, usage(programs), len(bench.TYPED), "key")
    finally:
        file.write_bytes(original)


def scroll_chat(app: App) -> int:
    """Scrolls up through a chat. Returns how many images that took."""
    x, y, width, height = bench.CHAT_TIMELINE
    images = app.images()
    for _ in range(CHAT_FRAMES):
        app.send(f"scroll {x + width // 2} {y + height // 2} {LINES_PER_FRAME}")
        time.sleep(1 / 60)
    drawn = app.images() - images
    if drawn < CHAT_FRAMES / 2:
        raise BenchError(f"the chat did not scroll: {drawn} images for {CHAT_FRAMES} wheel events")
    return drawn


def measure_chat(app: App, _file: Path) -> dict:
    time.sleep(SETTLE)
    got = app.memory("open_")
    scroll_chat(app)
    time.sleep(HIDE)
    return got | app.memory("scrolled_")


def measure_scrolling(app: App, _file: Path) -> dict:
    time.sleep(TIMED_SETTLE)
    programs = app.programs()
    before = usage(programs)
    drawn = scroll_chat(app)
    return per_unit(before, usage(programs), drawn, "frame")


def prepare_home(home: Path, scenario: Scenario, folder: Path | None) -> None:
    support = bench.desk.app_folder(home / "Library" / "Application Support")
    chats = scenario.name in WITH_CHATS
    (support / "config.toml").write_text(bench.CONFIG.format(dock="true" if chats else "false"))
    if chats:
        (support / "agent-chats").mkdir()
        # The app names a folder without symbolic links.
        folder = folder.resolve()
        store = support / "agent-chats" / f"{bench.workspace_hash(str(folder)):016x}.json"
        store.write_text(json.dumps(bench.chat_store(folder, bench.long_chat_message)))


def launch(scenario: Scenario, exe: Path, driver: Path, work: Path, **options) -> tuple[App, Path | None]:
    """The app with the files of a scenario, and the open file."""
    base = Path(tempfile.mkdtemp(prefix="app-", dir=work))
    home, file = base / "home", work / "files" / scenario.file if scenario.file else None
    folder = None
    if file:
        folder = work / "files" / scenario.file.split("/")[0]
    prepare_home(home, scenario, folder)
    return App(exe, driver, home, [folder, file] if file else [], **options), file


def measure(scenario: Scenario, exe: Path, driver: Path, work: Path, warm_up: bool = False) -> tuple[dict, str | None]:
    """One launch: the values it got and what went wrong.

    When a folder arrives while the app still restores its empty session, the app sometimes opens it
    in a second window. Such a launch is repeated.
    """
    for _ in range(LAUNCHES):
        got, error, windows = measure_once(scenario, exe, driver, work, warm_up)
        if windows < 2:
            return got, error
    return {}, "the app opened two windows"


def measure_once(scenario: Scenario, exe: Path, driver: Path, work: Path,
                 warm_up: bool) -> tuple[dict, str | None, int]:
    """The values of one launch, what went wrong, and how many windows it had."""
    app = None
    try:
        app, file = launch(scenario, exe, driver, work)
        startup = app.start()
        if warm_up or scenario.metrics is START:
            return {"startup": startup}, None, 1
        kind = {MEMORY: measure_memory, TYPING: measure_typing, CHAT: measure_chat,
                SCROLLING: measure_scrolling}
        try:
            return kind[scenario.metrics](app, file), None, app.windows()
        except BenchError as error:
            return {}, str(error), app.windows()
    except (BenchError, OSError, subprocess.CalledProcessError) as error:
        return {}, str(error), 1
    finally:
        if app:
            app.stop()


# --- the run -------------------------------------------------------------------------------

def build_driver(work: Path) -> Path:
    driver = work / "driver.dylib"
    subprocess.run(["clang", "-fobjc-arc", "-O1", "-dynamiclib", "-framework", "AppKit", "-framework",
                    "Metal", "-framework", "QuartzCore", "-o", str(driver), str(DRIVER)], check=True)
    return driver


def report(results: dict, scenarios: list[Scenario]) -> str:
    lines = [f"# CresoEdit on macOS, two builds compared ({results['date']})", ""]
    lines += [f"- {name.title()}: `{build['path']}` ({build['bytes'] / 2**20:.1f} MiB, "
              f"sha256 {build['sha256'][:12]})" for name, build in results["builds"].items()]
    lines += [f"- Machine: {results['machine']}; load average {results['load'][0]:.1f} at the start, "
              f"{results['load'][1]:.1f} at the end",
              f"- Window of 1440×900 points, {results['scale']} pixels per point; {results['runs']} runs "
              "per build, alternating", "",
              bench.table(scenarios, results["samples"], results["runs"]),
              "Median (smallest–largest value). **Bold** changes lie outside the range: the values of "
              "the two builds do not overlap."]
    if results["errors"]:
        lines += ["", "Failed measurements:", "", *(f"- {error}" for error in results["errors"])]
    return "\n".join(lines) + "\n"


def compare(args: argparse.Namespace, scenarios: list[Scenario], work: Path) -> dict:
    # Copies, so a build cannot replace a program during the run, and an open CresoEdit is another.
    exes = {name: Path(shutil.copy(getattr(args, name), work / name)) for name in BUILDS}
    driver = build_driver(work)
    bench.write_files(work / "files", scenarios)
    for exe in exes.values():
        measure(SCENARIOS[0], exe, driver, work, warm_up=True)  # macOS checks a new program first
    samples = {s.name: {m.key: {b: [] for b in BUILDS} for m in s.metrics} for s in scenarios}
    errors, load = [], [os.getloadavg()[0]]
    for timed in (False, True):
        launches = [(scenario, run, build) for run in range(args.runs) for scenario in scenarios
                    if (scenario.metrics in TIMED) is timed for build in bench.build_order(run)]
        pool = ThreadPoolExecutor(1 if timed else args.jobs)
        try:
            results = pool.map(lambda one: measure(one[0], exes[one[2]], driver, work), launches)
            for (scenario, run, build), (got, error) in zip(launches, results):
                for metric in scenario.metrics:
                    samples[scenario.name][metric.key][build].append(got.get(metric.key))
                bench.log(f"{scenario.name} {run + 1}/{args.runs} {build}: " + (error or ", ".join(
                    f"{m.key} {got[m.key]:.{m.digits}f}" for m in scenario.metrics if m.key in got)))
                if error:
                    errors.append(f"{scenario.name}, {build}, run {run + 1}: {error}")
        finally:
            pool.shutdown(cancel_futures=True)  # after Ctrl+C, no launch follows
    machine = subprocess.run(["sysctl", "-n", "machdep.cpu.brand_string"], capture_output=True,
                             text=True, check=True).stdout.strip()
    version = subprocess.run(["sw_vers", "-productVersion"], capture_output=True, text=True,
                             check=True).stdout.strip()
    return {"date": time.strftime("%Y-%m-%d %H:%M"), "machine": f"{machine}, macOS {version}",
            "runs": args.runs, "samples": samples, "errors": errors, "scale": args.scale,
            "load": [*load, os.getloadavg()[0]],
            "builds": {name: bench.describe_build(getattr(args, name)) for name in BUILDS}}


def pictures(app: App, name: Path) -> set[bytes]:
    """The different pictures of a second: with the text cursor and without it."""
    taken = {}
    for _ in range(5):
        file = app.home / "picture.png"
        app.send(f"picture {file}")
        taken.setdefault(file.read_bytes(), len(taken) + 1)
        time.sleep(0.25)
    for picture, number in taken.items():
        name.with_name(f"{name.name}-{number}.png").write_bytes(picture)
    return set(taken)


def take_pictures(args: argparse.Namespace, scenarios: list[Scenario], work: Path) -> list[str]:
    """Pictures of every scenario by both builds. Returns the scenarios whose pictures differ."""
    driver = build_driver(work)
    bench.write_files(work / "files", scenarios)
    args.pictures.mkdir(parents=True, exist_ok=True)

    def take(one: tuple[Scenario, str]) -> set[bytes]:
        scenario, build = one
        app, _ = launch(scenario, getattr(args, build), driver, work, pictures=True)
        try:
            app.start()
            time.sleep(SETTLE)
            return pictures(app, args.pictures / f"{scenario.name}-{build}")
        finally:
            app.stop()

    with ThreadPoolExecutor(args.jobs) as pool:
        taken = list(pool.map(take, [(s, build) for s in scenarios for build in BUILDS]))
    return [s.name for s, before, after in zip(scenarios, taken[::2], taken[1::2]) if before != after]


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("before", type=bench.executable, metavar="BEFORE", help="the first program")
    parser.add_argument("after", type=bench.executable, metavar="AFTER", help="the program to compare")
    parser.add_argument("--scenario", action="append", choices=[s.name for s in SCENARIOS],
                        help="measure only this scenario (repeatable; default: all)")
    parser.add_argument("--runs", type=bench.positive, default=7,
                        help="launches per build and scenario (default 7)")
    parser.add_argument("--jobs", type=bench.positive, default=4,
                        help="launches at the same time, for memory only (default 4)")
    parser.add_argument("--scale", choices=("1", "2"), default="2",
                        help="pixels per point; 2 is a Retina display (default)")
    parser.add_argument("--json", type=Path, metavar="FILE", help="also write every value to FILE")
    parser.add_argument("--pictures", type=Path, metavar="FOLDER",
                        help="measure nothing; write what both builds draw and compare it")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    if sys.platform != "darwin":
        bench.log("ERROR: this benchmark runs on macOS only.")
        return 1

    def interrupt(*_):
        raise KeyboardInterrupt

    for number in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, interrupt)
    scenarios = [s for s in SCENARIOS if not args.scenario or s.name in args.scenario]
    ENVIRONMENT["CRESO_BENCH_SCALE"] = args.scale
    try:
        # Not the default folder: a socket's path may have 104 characters.
        with tempfile.TemporaryDirectory(prefix="creso-bench-", dir="/tmp") as folder:
            work = Path(folder).resolve()
            if args.pictures:
                differ = take_pictures(args, scenarios, work)
                bench.log(f"Different: {', '.join(differ)}" if differ else "All pictures are the same.")
                return int(bool(differ))
            results = compare(args, scenarios, work)
    except KeyboardInterrupt:
        bench.log("Stopped; everything was cleaned up.")
        return 130
    except (BenchError, OSError, subprocess.CalledProcessError) as error:
        bench.log(f"ERROR: {error}")
        return 1
    sys.stdout.write(report(results, scenarios))
    if args.json:
        args.json.write_text(json.dumps(results, indent=2) + "\n")
    return int(bool(results["errors"]))


if __name__ == "__main__":
    sys.exit(main())
