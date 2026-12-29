#!/usr/bin/env python3
"""Takes reference pictures of CresoEdit's main views, and compares two sets of them (Linux).

    python3 -I scripts/reference-screenshots.py take APP FOLDER [--view NAME] [--theme dark|light]
    python3 -I scripts/reference-screenshots.py compare BEFORE AFTER [--marked FOLDER]

APP is a `cresoedit` program, best a release build. Every view opens in a private headless Sway and
a sandbox without network, with its own small project, so nothing appears on the desktop and an open
CresoEdit is not touched. The pictures do not belong into the repository. See docs/kit/screenshots.md.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import contextlib
import hashlib
import importlib.util
import json
import os
import shutil
import signal
import struct
import subprocess
import sys
import threading
import time
import urllib.request
from dataclasses import dataclass
from pathlib import Path

sys.dont_write_bytecode = True  # no scripts/__pycache__ in the checkout
ROOT = Path(__file__).resolve().parent.parent


def load(name: str):
    """A script next to this one as a module (`python3 -I` has no import path for them)."""
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"),
                                                  Path(__file__).with_name(f"{name}.py"))
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


proc = load("bench-editors-linux")
desk = load("bench-app-session")
views = load("reference-screenshots-views")
Failure = desk.BenchError

THEMES = {"dark": "creso-espresso", "light": "creso-daylight"}
TOOLS = (*desk.TOOLS, "bwrap", "magick")
# What the app finds in /usr/bin: no agent CLI and no `gh` of this machine.
APP_TOOLS = (*desk.APP_TOOLS, "ls")
# A view is ready when its picture has stayed the same for this long. A blinking caret alternates
# between two pictures, so two may take turns.
CALM, PATIENCE, SAMPLE = 1.3, 15.0, 0.1
READY = 0.7  # the same before the steps of a view

PACKAGES_URL = "https://github.com/cresohq/cresoedit-addons/releases/download/addon-{id}-v{version}/{file}.zip"


@dataclass(frozen=True)
class Package:
    """A published package, pinned so that every run shows the same."""
    id: str
    version: str
    sha256: str
    place: str  # where the app keeps it, below the demo folder
    platform: str = ""

    @property
    def file(self) -> str:
        return f"{self.id}-{self.version}" + (f"-{self.platform}" if self.platform else "")


LANGUAGES = "home/.config/cresoedit/languages"
PACKAGES = (
    Package("creso.language-rust", "1.0.0",
            "c995166a44df6ab7bf138af87223ed3d35c1e4bb7baf8f1319578320aff6bf00", f"{LANGUAGES}/rust.zip"),
    Package("creso.language-markdown", "1.0.0",
            "4ca5d1ece8dcee3f73e7b21347e240c5d08023af7c2ed45f827c63ef1a793e81", f"{LANGUAGES}/markdown.zip"),
    Package("creso.language-toml", "1.0.0",
            "c9d613d52dc133cbf86a455d08a8e4d1708b28872a27c6df53a3f564784d0aa2", f"{LANGUAGES}/toml.zip"),
    Package("creso.tables", "1.0.3",
            "e164990343f5c54a84cd0cf94df3a90364d6b7e1795a8e4258202515b2477a5e",
            "home/.data/cresoedit/addons/creso.tables.zip", "linux-x86_64"),
)

CONFIG = """schema_version = 1
onboarding_completed = true
auto_check_updates = false
auto_update_agent_clis = false
auto_check_extension_updates = false
suggest_language_packs = false
agent_chat_tips = false
keep_awake = "off"
theme_id = "{theme}"
"""


def log(text: str) -> None:
    sys.stderr.write(text + "\n")
    sys.stderr.flush()


# --- packages ------------------------------------------------------------------------------

def package_folder() -> Path:
    target = Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target")
    return target / "reference-screenshots"


def fetch_packages(folder: Path) -> None:
    """Downloads the packages that are not there yet and checks all of them."""
    folder.mkdir(parents=True, exist_ok=True)
    for package in PACKAGES:
        path = folder / f"{package.file}.zip"
        if not path.is_file():
            url = PACKAGES_URL.format(id=package.id, version=package.version, file=package.file)
            with urllib.request.urlopen(url, timeout=60) as reply:
                data = reply.read()
            partial = path.with_suffix(f".{os.getpid()}")
            partial.write_bytes(data)
            partial.replace(path)
        if hashlib.sha256(path.read_bytes()).hexdigest() != package.sha256:
            path.unlink()
            raise Failure(f"{path.name} was not the expected package and is deleted; try again")


# --- one view ------------------------------------------------------------------------------

def config_text(view, theme: str) -> str:
    own = {line.split(" = ")[0] for line in view.config.splitlines()}
    base = CONFIG.format(theme=THEMES[theme]).splitlines()
    return "\n".join(line for line in base if line.split(" = ")[0] not in own) + "\n" + view.config


def write_demo(demo: Path, view, theme: str, packages: Path) -> None:
    home = demo / "home"
    (demo / "tmp").mkdir(parents=True)
    (demo / "rt").mkdir(mode=0o700)
    for base in (".data", ".state"):
        desk.app_folder(home / base)
    for package in PACKAGES:
        (demo / package.place).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(packages / f"{package.file}.zip", demo / package.place)
    config = home / ".config/cresoedit"
    config.mkdir(parents=True, exist_ok=True)
    (config / "config.toml").write_text(config_text(view, theme), encoding="utf-8")
    if view.project:
        views.write_project(home / "harbor")
    (demo / "bin").mkdir()
    views.write_gh(demo / "bin/gh")
    if view.prepare:
        view.prepare(demo)


def sandbox(demo: Path, app: Path, display: Path, arguments: list[str]) -> list[str]:
    """The `bwrap` command: fixed paths, no network, and only the listed programs."""
    inside, home = str(views.DEMO), str(views.HOME)
    command = ["bwrap", "--dev-bind", "/", "/", "--tmpfs", "/tmp", "--tmpfs", "/home", "--tmpfs", "/usr/bin"]
    for tool in APP_TOOLS:
        found = shutil.which(tool, path="/usr/bin")
        if found:
            command += ["--ro-bind", os.path.realpath(found), f"/usr/bin/{tool}"]
    command += ["--bind", str(demo), inside, "--ro-bind", str(app), "/tmp/cresoedit",
                "--ro-bind", str(display), "/tmp/wayland", "--unshare-net",
                # With its own process numbers, everything in the sandbox ends with it.
                "--unshare-pid", "--proc", "/proc", "--die-with-parent", "--chdir", home, "--clearenv"]
    environment = {
        "HOME": home, "USER": "ada", "LANG": "C.UTF-8", "TZ": "UTC", "SHELL": "/usr/bin/sh", "PS1": "$ ",
        "PATH": f"{inside}/bin:/usr/bin", "GH_BIN": f"{inside}/bin/gh", "TMPDIR": f"{inside}/tmp",
        "XDG_RUNTIME_DIR": f"{inside}/rt", "WAYLAND_DISPLAY": "/tmp/wayland",
        "XDG_CONFIG_HOME": f"{home}/.config", "XDG_DATA_HOME": f"{home}/.data",
        "XDG_STATE_HOME": f"{home}/.state", "XDG_CACHE_HOME": f"{home}/.cache",
    }
    for name, value in environment.items():
        command += ["--setenv", name, value]
    return [*command, "/tmp/cresoedit", *arguments]


class Stage(desk.Session):
    """A private desktop that shows one view after the other."""

    def __init__(self):
        super().__init__(proc, accessibility=False)

    def start(self) -> None:
        super().start()
        # Without a keyboard no window has the focus, and wtype takes its own away when it ends.
        self.spawn(["wtype", "-s", "86400000"], self.env, "keyboard.log")

    def open(self, view, theme: str, exe: Path, packages: Path):
        base = self.root / "app"
        demo = base / "demo"
        write_demo(demo, view, theme, packages)
        targets = [str(views.PROJECT)] if view.project else []
        targets += [str(views.PROJECT / name) for name in view.open]
        self.pointer.move(desk.WIDTH - 1, desk.HEIGHT - 1)
        while self.events.message(time.monotonic() + 0.01):
            pass
        command = sandbox(demo, exe, self.root / "rt" / self.env["WAYLAND_DISPLAY"], targets)
        started = time.monotonic()
        process, marker = self.spawn(command, self.env, "app/app.log", base)
        return desk.App(process, marker, base, started)

    def wait_for_file(self, app, name: str) -> None:
        """Until the window title says that the project and the file are open."""
        while time.monotonic() - app.started < PATIENCE:
            found = self.events.message(time.monotonic() + 0.25)
            window = found[1].get("container", {}) if found else {}
            # The window of the view before may still say goodbye.
            if (window.get("name") or "").startswith(f"{name} — ") and window.get("pid") in self.pids(app):
                return
            if app.process.poll() is not None:
                raise Failure(f"the app ended: {app.log_tail()}")
        raise Failure(f"{name} was not open after {PATIENCE:g} s")

    def act(self, steps) -> None:
        """Runs the steps. Keys in a row go through one virtual keyboard."""
        keys: list[str] = []

        def type_keys() -> None:
            if keys:
                # The app needs a moment to notice the new keyboard.
                self.run(["wtype", "-s", "500", *keys], timeout=30)
                keys.clear()

        for step in steps:
            if isinstance(step, views.Keys):
                keys.extend(step.args)
                continue
            type_keys()
            if isinstance(step, views.Wheel):
                self.wheel_down(step.notches)
                continue
            self.pointer.move(step.x, step.y)
            time.sleep(0.15)
            if step.button:
                self.press_button(0x111 if step.button == "right" else self.pointer.LEFT_BUTTON)
                time.sleep(0.35)
        type_keys()

    def press_button(self, button: int) -> None:
        for state in (1, 0):
            self.pointer.event(2, "II", button, state)
            time.sleep(0.05)

    def wheel_down(self, notches: int) -> None:
        for _ in range(notches):
            self.pointer.request(self.pointer.POINTER, 5, struct.pack("=I", 0))
            self.pointer.event(7, "Iii", 0, 15 * 256, 1)
            time.sleep(0.03)
        time.sleep(0.3)

    def calm_picture(self, app, calm: float = CALM) -> bytes:
        """The picture once it no longer changes."""
        whole = (0, 0, desk.WIDTH, desk.HEIGHT)
        start = time.monotonic()
        seen: list[tuple[float, bytes]] = []
        while True:
            if app.process.poll() is not None:
                raise Failure(f"the app ended: {app.log_tail()}")
            picture = self.screenshot(whole)
            now = time.monotonic()
            seen = [entry for entry in seen if now - entry[0] <= calm] + [(now, picture)]
            if now - start > calm:
                steady = steady_picture([entry[1] for entry in seen])
                if steady is not None:
                    return steady
            if now - start > PATIENCE:
                raise Failure(f"still changes after {PATIENCE:g} s")
            time.sleep(SAMPLE)


def steady_picture(pictures: list[bytes]) -> bytes | None:
    """The picture that stayed, or None. Two that take turns are a blinking caret, and it is always
    the same one of them; a single change from one to the other is a view that just finished."""
    different = set(pictures)
    changes = sum(before != after for before, after in zip(pictures, pictures[1:]))
    if len(different) == 1 or len(different) == 2 and changes >= 2:
        return max(different)
    return None


def take_view(stage: Stage, view, theme: str, exe: Path, packages: Path) -> bytes:
    app = None
    try:
        app = stage.open(view, theme, exe, packages)
        stage.wait_for_window(app)
        if view.open:
            stage.wait_for_file(app, Path(view.open[-1]).name)
        if view.steps:
            stage.calm_picture(app, READY)
            stage.act(view.steps)
        return stage.calm_picture(app)
    finally:
        if app:
            stage.stop_app(app)
        shutil.rmtree(stage.root / "app", ignore_errors=True)


# --- pictures ------------------------------------------------------------------------------

def save_picture(ppm: bytes, path: Path) -> None:
    """Lossless, about 60 KB."""
    path.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(["magick", "ppm:-", "-define", "webp:lossless=true", "-define", "webp:method=4",
                    str(path)], input=ppm, check=True)


def read_picture(path: Path) -> tuple[int, int, bytes]:
    ppm = subprocess.run(["magick", str(path), "-depth", "8", "ppm:-"], capture_output=True, check=True).stdout
    kind, size, _, pixels = ppm.split(b"\n", 3)
    if kind != b"P6":
        raise Failure(f"cannot read {path}")
    width, height = map(int, size.split())
    return width, height, pixels


def without(pixels: bytes, width: int, parts: list) -> bytes:
    """The picture with these parts (what, x, y, width, height) painted black."""
    result = bytearray(pixels)
    for _, x, y, wide, high in parts:
        for row in range(y, y + high):
            start = (row * width + x) * 3
            result[start:start + wide * 3] = bytes(wide * 3)
    return bytes(result)


def changed_area(before: bytes, after: bytes, width: int) -> tuple[int, int, int, int] | None:
    """The smallest rectangle (x, y, width, height) around all different pixels."""
    if before == after:
        return None
    line = width * 3
    rows, left, right = [], width, 0
    for row in range(len(before) // line):
        old, new = before[row * line:(row + 1) * line], after[row * line:(row + 1) * line]
        if old != new:
            rows.append(row)
            places = [index // 3 for index in range(line) if old[index] != new[index]]
            left, right = min(left, places[0]), max(right, places[-1])
    return left, rows[0], right - left + 1, rows[-1] - rows[0] + 1


def compare_folders(before: Path, after: Path, marked: Path | None) -> list[str]:
    """What differs between two sets. Parts named as changing in either set do not count."""
    notes = [json.loads((folder / "views.json").read_text()) for folder in (before, after)]
    names = [{path.relative_to(folder).as_posix() for path in folder.glob("*/*.webp")} for folder in (before, after)]
    result = [f"{name}: only in {before}" for name in sorted(names[0] - names[1])]
    result += [f"{name}: only in {after}" for name in sorted(names[1] - names[0])]

    def compare(name: str) -> str | None:
        old, new = read_picture(before / name), read_picture(after / name)
        if old[:2] != new[:2]:
            return f"{name}: {old[0]}x{old[1]} became {new[0]}x{new[1]}"
        parts = [part for note in notes for part in note["changing"].get(Path(name).stem, [])]
        width = old[0]
        area = changed_area(without(old[2], width, parts), without(new[2], width, parts), width)
        if area is None:
            return None
        x, y, wide, high = area
        if marked:
            path = marked / name
            path.parent.mkdir(parents=True, exist_ok=True)
            subprocess.run(["magick", str(after / name), "-fill", "none", "-stroke", "red", "-strokewidth", "2",
                            "-draw", f"rectangle {x - 3},{y - 3} {x + wide + 2},{y + high + 2}", str(path)],
                           check=True)
        return f"{name}: differs in {wide}x{high} at {x},{y}"

    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        result += filter(None, pool.map(compare, sorted(names[0] & names[1])))
    return result


# --- the run -------------------------------------------------------------------------------

def take(args) -> int:
    wanted = [(view, theme) for view in views.VIEWS for theme in THEMES
              if (not args.view or view.name in args.view) and args.theme in (None, theme)]
    packages = package_folder()
    fetch_packages(packages)
    failures: list[str] = []
    lock, stop = threading.Lock(), threading.Event()

    def work(stage: Stage) -> None:
        """Takes views until none are left."""
        while not stop.is_set():
            with lock:
                if not wanted:
                    return
                view, theme = wanted.pop(0)
            path = args.folder / theme / f"{view.name}.webp"
            try:
                save_picture(take_view(stage, view, theme, args.app, packages), path)
                log(f"{theme}/{view.name}")
            except Exception as error:  # every missing picture is named at the end
                path.unlink(missing_ok=True)
                failures.append(f"{theme}/{view.name}")
                if not stop.is_set():
                    log(f"! {theme}/{view.name}: {error}")

    # A picture of a view that no longer exists must not look like a fresh one.
    if not args.view and not args.theme:
        for theme in THEMES:
            for path in (args.folder / theme).glob("*.webp"):
                path.unlink()
    args.folder.mkdir(parents=True, exist_ok=True)
    with args.app.open("rb") as handle:
        digest = hashlib.file_digest(handle, "sha256").hexdigest()
    (args.folder / "views.json").write_text(json.dumps({
        "app_sha256": digest,
        "packages": {package.id: package.version for package in PACKAGES},
        "changing": {view.name: view.changing for view in views.VIEWS if view.changing},
    }, indent=2) + "\n")
    # The desktops start and end in this thread, which gets the signals. On Ctrl+C they close first;
    # that ends what the workers wait for.
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool, contextlib.ExitStack() as stages:
        started = [stages.enter_context(Stage()) for _ in range(min(args.jobs, len(wanted)))]
        stages.callback(stop.set)
        for worker in [pool.submit(work, stage) for stage in started]:
            worker.result()
    if failures:
        log(f"ERROR: {len(failures)} pictures are missing: {', '.join(sorted(failures))}")
    return int(bool(failures))


def compare(args) -> int:
    differences = compare_folders(args.before, args.after, args.marked)
    sys.stdout.write("".join(f"{line}\n" for line in differences) or "Both sets show the same.\n")
    return int(bool(differences))


def program(value: str) -> Path:
    path = Path(value).expanduser().resolve()
    if not path.is_file() or not os.access(path, os.X_OK):
        raise argparse.ArgumentTypeError(f"{value} is not a program")
    return path


def picture_set(value: str) -> Path:
    path = Path(value)
    if not (path / "views.json").is_file():
        raise argparse.ArgumentTypeError(f"{value} has no pictures of this script")
    return path


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    commands = parser.add_subparsers(required=True)
    taking = commands.add_parser("take", help="take the pictures")
    taking.add_argument("app", type=program, metavar="APP")
    taking.add_argument("folder", type=Path, metavar="FOLDER", help="gets dark/ and light/")
    taking.add_argument("--view", action="append", choices=[view.name for view in views.VIEWS], metavar="NAME",
                        help="only this view (repeatable)")
    taking.add_argument("--theme", choices=THEMES, help="only this theme")
    taking.add_argument("--jobs", type=int, choices=range(1, 13), metavar="N",
                        default=max(1, min(8, (os.cpu_count() or 1) // 3)),
                        help="desktops at the same time (default: a third of the processor cores, at most 8)")
    taking.set_defaults(run=take)
    comparing = commands.add_parser("compare", help="name the pictures that differ")
    comparing.add_argument("before", type=picture_set, metavar="BEFORE")
    comparing.add_argument("after", type=picture_set, metavar="AFTER")
    comparing.add_argument("--marked", type=Path, metavar="FOLDER", help="write AFTER with the differences framed")
    comparing.set_defaults(run=compare)
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    if not sys.platform.startswith("linux"):
        log("ERROR: this script runs on Linux only.")
        return 1
    missing = [tool for tool in TOOLS if shutil.which(tool) is None]
    if missing:
        log("ERROR: not installed: " + ", ".join(missing))
        return 1

    def interrupt(*_):
        raise KeyboardInterrupt

    for number in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, interrupt)
    try:
        return args.run(args)
    except KeyboardInterrupt:
        log("Stopped; everything was cleaned up.")
        return 130
    except (Failure, OSError, subprocess.CalledProcessError) as error:
        log(f"ERROR: {error}")
        return 1


if __name__ == "__main__":
    sys.exit(main())
