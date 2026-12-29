"""Private desktop for bench-app.py: headless Sway, D-Bus, pointer, and `/proc` readings (Linux).

Loaded by bench-app.py; do not run directly. Everything the benchmark starts carries a marker in
its environment and keeps its files in one temporary folder. `Session.close` stops the marked
processes, also those that left their parent, and deletes the folder.
"""

from __future__ import annotations

import json
import os
import re
import shutil
import signal
import socket
import struct
import subprocess
import tempfile
import time
import uuid
from pathlib import Path

WIDTH, HEIGHT = 1920, 1080
BURST_MS = 120
TOOLS = ("sway", "wtype", "grim", "dbus-daemon", "dbus-send", "git")
# What the app may run. Agent CLIs stay out: it would ask each installed one for its version and
# models during startup, which measures those programs instead of CresoEdit. (It also looks in a
# few system folders on its own, see SYSTEM_BIN_DIRS in creso-core.)
APP_TOOLS = ("git", "sh", "bash", "env", "cat", "uname", "true")
A11Y_SERVICE = Path("/usr/share/dbus-1/services/org.a11y.Bus.service")

SWAY_CONFIG = f"""xwayland disable
output * resolution {WIDTH}x{HEIGHT}@60Hz position 0 0 scale 1
default_border none
focus_follows_mouse no
"""

BUS_CONFIG = """<busconfig>
  <type>session</type>
  <listen>unix:path={runtime}/bus</listen>
  <auth>EXTERNAL</auth>
  <servicedir>{services}</servicedir>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"""


class BenchError(Exception):
    """A measurement or the private desktop failed."""


# --- readings ------------------------------------------------------------------------------

def parse_memory(text: str) -> tuple[int, int]:
    """(PSS, anonymous part of it) in KiB from `/proc/<pid>/smaps_rollup`."""
    values = dict(re.findall(r"^(Pss|Pss_Anon):\s*(\d+) kB$", text, re.M))
    if len(values) != 2:
        raise BenchError("smaps_rollup has no Pss and Pss_Anon (needs Linux 5.4 or newer)")
    return int(values["Pss"]), int(values["Pss_Anon"])


def parse_drm(text: str) -> tuple[str, str, int] | None:
    """(driver, client, resident bytes) from one DRM `fdinfo`; None when it does not say."""
    driver = re.search(r"^drm-driver:\s*(\S+)", text, re.M)
    client = re.search(r"^drm-client-id:\s*(\d+)", text, re.M)
    regions = re.findall(r"^drm-resident-\S+:\s*(\d+) ?(KiB|MiB|)$", text, re.M)
    if not driver or not client or not regions:
        return None
    scale = {"": 1, "KiB": 2**10, "MiB": 2**20}
    return driver[1], client[1], sum(int(value) * scale[unit] for value, unit in regions)


def graphics_bytes(fdinfos: list[str]) -> dict[str, int]:
    """Resident graphics buffers per driver; a client opened through several files counts once."""
    clients = {}
    for text in fdinfos:
        found = parse_drm(text)
        if found:
            clients[found[:2]] = found[2]
    totals: dict[str, int] = {}
    for (driver, _), size in clients.items():
        totals[driver] = totals.get(driver, 0) + size
    return totals


def accessible_apps(reply: str) -> int:
    """Number of apps in the `dbus-send` reply to the accessibility registry's GetChildren."""
    return len(re.findall(r'^\s*string ":', reply, re.M))


def frame_times(trace: str) -> list[list[float]]:
    """For every click in a Wayland trace: when its frames went out, in ms after its end. Frames
    that follow later than `BURST_MS` have another cause, such as the blinking caret."""
    clicks, released, burst = [], 0.0, False
    for line in trace.splitlines():
        found = re.match(r"\[(\d+):(\d+):(\d+\.\d+)\]\s+(.*)", line)
        if not found:
            continue
        at = (int(found[1]) * 3600 + int(found[2]) * 60 + float(found[3])) * 1000
        message = found[4]
        if re.search(r"wl_pointer#\d+\.button\(", message):
            burst = message.endswith(", 0)")
            if burst:
                released = at
                clicks.append([])
        elif burst and re.search(r"-> wl_surface#\d+\.commit\(", message):
            frames = clicks[-1]
            burst = at - released - (frames[-1] if frames else 0) < BURST_MS
            if burst:
                frames.append(at - released)
    return clicks


class CpuMeter:
    """Adds up CPU time from repeated per-thread readings, so threads that ended still count."""

    def __init__(self, first: dict[tuple[int, int], int]):
        self.last = dict(first)
        self.used = 0

    def add(self, reading: dict[tuple[int, int], int]) -> None:
        for thread, value in reading.items():
            before = self.last.get(thread, 0)
            # A smaller value belongs to a new thread that got the number of an ended one.
            self.used += value - before if value >= before else value
        self.last = dict(reading)


def thread_cpu(pids: list[int]) -> dict[tuple[int, int], int]:
    """Nanoseconds of CPU time per (process, thread) from `/proc/<pid>/task/*/schedstat`."""
    reading = {}
    for pid in pids:
        try:
            threads = os.listdir(f"/proc/{pid}/task")
        except OSError:
            continue
        for thread in threads:
            try:
                text = Path(f"/proc/{pid}/task/{thread}/schedstat").read_text()
            except OSError:
                continue
            reading[pid, int(thread)] = int(text.split()[0])
    return reading


def fdinfos(pid: int) -> list[str]:
    texts = []
    try:
        names = os.listdir(f"/proc/{pid}/fdinfo")
    except OSError:
        return texts
    for name in names:
        try:
            texts.append(Path(f"/proc/{pid}/fdinfo/{name}").read_text())
        except OSError:
            continue
    return texts


# --- Sway and Wayland ----------------------------------------------------------------------

class SwayEvents:
    """Subscribes to Sway's window events, so a window is seen the moment it is mapped."""

    MAGIC = b"i3-ipc"

    def __init__(self, path: Path):
        self.socket = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        try:
            self.socket.settimeout(5)
            self.socket.connect(str(path))
            payload = b'["window"]'
            self.socket.sendall(self.MAGIC + struct.pack("=II", len(payload), 2) + payload)
            self.buffer = b""
            _, reply = self.message(time.monotonic() + 5) or (0, {})
            if not reply.get("success"):
                raise BenchError("Sway refused the window subscription")
        except BaseException:
            self.socket.close()
            raise

    def message(self, deadline: float) -> tuple[int, dict] | None:
        """The next message as (type, body); None when the deadline passes first."""
        while True:
            if len(self.buffer) >= 14:
                size, kind = struct.unpack_from("=II", self.buffer, 6)
                if len(self.buffer) >= 14 + size:
                    body = self.buffer[14:14 + size]
                    self.buffer = self.buffer[14 + size:]
                    return kind, json.loads(body)
            left = deadline - time.monotonic()
            if left <= 0:
                return None
            self.socket.settimeout(left)
            try:
                data = self.socket.recv(65536)
            except TimeoutError:
                return None
            if not data:
                raise BenchError("the headless Sway ended")
            self.buffer += data

    def close(self) -> None:
        self.socket.close()


class Pointer:
    """A virtual mouse (wlr-virtual-pointer). A headless Sway has none, and its own `cursor`
    commands do not reach apps then. The mouse exists as long as the connection is open."""

    REGISTRY, SYNC, MANAGER, POINTER = 2, 3, 4, 5
    INTERFACE = "zwlr_virtual_pointer_manager_v1"
    LEFT_BUTTON = 0x110

    def __init__(self, path: Path):
        self.socket = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        try:
            self.socket.settimeout(5)
            self.socket.connect(str(path))
            self.request(1, 1, struct.pack("=I", self.REGISTRY))
            self.request(1, 0, struct.pack("=I", self.SYNC))
            name = self.find_manager()
            interface = self.INTERFACE.encode() + b"\0"
            interface += b"\0" * (-len(interface) % 4)
            self.request(self.REGISTRY, 0, struct.pack("=II", name, len(self.INTERFACE) + 1)
                         + interface + struct.pack("=II", 1, self.MANAGER))
            self.request(self.MANAGER, 0, struct.pack("=II", 0, self.POINTER))
        except BaseException:
            self.socket.close()
            raise

    def find_manager(self) -> int:
        buffer, name = b"", None
        while True:
            data = self.socket.recv(65536)
            if not data:
                raise BenchError("Sway closed the Wayland connection")
            buffer += data
            while len(buffer) >= 8:
                target, header = struct.unpack_from("=II", buffer)
                if len(buffer) < header >> 16:
                    break
                body, buffer = buffer[8:header >> 16], buffer[header >> 16:]
                if target == self.REGISTRY:
                    number, size = struct.unpack_from("=II", body)
                    if body[8:8 + size - 1].decode() == self.INTERFACE:
                        name = number
                elif target == self.SYNC:
                    if name is None:
                        raise BenchError("Sway offers no virtual pointer")
                    return name

    def request(self, target: int, code: int, body: bytes = b"") -> None:
        self.socket.sendall(struct.pack("=II", target, (len(body) + 8) << 16 | code) + body)

    def event(self, code: int, form: str, *values: int) -> None:
        now = int(time.monotonic() * 1000) & 0xFFFFFFFF
        self.request(self.POINTER, code, struct.pack("=I" + form, now, *values))
        self.request(self.POINTER, 4)  # frame

    def move(self, x: int, y: int) -> None:
        self.event(1, "IIII", x, y, WIDTH, HEIGHT)

    def click(self) -> None:
        for state in (1, 0):
            self.event(2, "II", self.LEFT_BUTTON, state)
            time.sleep(0.05)

    def scroll(self, notches: int) -> None:
        """Turns the mouse wheel, up when `notches` is negative."""
        self.request(self.POINTER, 5, struct.pack("=I", 0))
        self.event(7, "Iii", 0, notches * 15 * 256, notches)

    def close(self) -> None:
        self.socket.close()


# --- the session ---------------------------------------------------------------------------

def session_env(root: Path, inherited: dict[str, str]) -> dict[str, str]:
    """The environment of Sway and D-Bus: no way back to the user's desktop or folders."""
    drop = ("DISPLAY", "WAYLAND_", "HYPRLAND_", "SWAY", "I3SOCK", "XDG_", "DBUS_", "WLR_", "CRESO_")
    env = {key: value for key, value in inherited.items() if not key.startswith(drop)}
    env.update(
        profile_env(root / "session"),
        XDG_RUNTIME_DIR=str(root / "rt"),
        DBUS_SESSION_BUS_ADDRESS=f"unix:path={root / 'rt' / 'bus'}",
        SWAYSOCK=str(root / "rt" / "sway"),
        WLR_BACKENDS="headless",
        WLR_LIBINPUT_NO_DEVICES="1",
        # dbus-broker starts services through the user's systemd, which this session cannot reach.
        ATSPI_DBUS_IMPLEMENTATION="dbus-daemon",
    )
    # Which graphics card draws is the machine's choice, not a leftover of the desktop.
    for key in ("WLR_RENDER_DRM_DEVICE", "WLR_RENDERER"):
        if key in inherited:
            env[key] = inherited[key]
    return env


def app_folder(base: Path) -> Path:
    """`cresoedit` in `base`, for files a build of either kind finds: a debug build keeps its data
    and state in `cresoedit-dev` (crates/creso-core/src/paths/own.rs), here a link to the same folder."""
    folder = base / "cresoedit"
    folder.mkdir(parents=True, exist_ok=True)
    link = base / "cresoedit-dev"
    if not link.is_symlink():
        link.symlink_to(folder.name, target_is_directory=True)
    return folder


def profile_env(base: Path) -> dict[str, str]:
    return {
        "HOME": str(base / "home"),
        "XDG_CONFIG_HOME": str(base / "config"),
        "XDG_DATA_HOME": str(base / "data"),
        "XDG_STATE_HOME": str(base / "state"),
        "XDG_CACHE_HOME": str(base / "cache"),
        "TMPDIR": str(base / "tmp"),
    }


class App:
    """One running CresoEdit with its own profile folder."""

    def __init__(self, process: subprocess.Popen, marker: str, base: Path, started: float):
        self.process, self.marker, self.base, self.started = process, marker, base, started

    def log_tail(self) -> str:
        try:
            lines = (self.base / "app.log").read_text(errors="replace").splitlines()
        except OSError:
            return ""
        return " | ".join(lines[-3:])


class Session:
    """Owns the temporary folder and every process of a benchmark run."""

    def __init__(self, proc, accessibility: bool):
        self.proc = proc  # bench-editors-linux.py: finds marked processes
        self.accessibility = accessibility
        self.root: Path | None = None
        self.markers: list[str] = []
        self.children: list[subprocess.Popen] = []
        self.events: SwayEvents | None = None
        self.pointer: Pointer | None = None

    def __enter__(self) -> Session:
        try:
            self.start()
        except BaseException:
            self.close()
            raise
        return self

    def __exit__(self, *_) -> None:
        self.close()

    def start(self) -> None:
        self.root = Path(tempfile.mkdtemp(prefix="creso-bench-", dir="/tmp"))
        for name in ("rt", "services", "bin"):
            (self.root / name).mkdir(mode=0o700)
        self.make_profile(self.root / "session")
        self.env = session_env(self.root, dict(os.environ))
        for tool in APP_TOOLS:
            found = shutil.which(tool)
            if found:
                (self.root / "bin" / tool).symlink_to(found)
        if A11Y_SERVICE.is_file():
            shutil.copy(A11Y_SERVICE, self.root / "services")
        elif self.accessibility:
            raise BenchError(f"--accessibility on needs {A11Y_SERVICE} (package at-spi2-core)")
        bus = self.root / "bus.conf"
        bus.write_text(BUS_CONFIG.format(runtime=self.root / "rt", services=self.root / "services"))
        config = self.root / "sway.conf"
        config.write_text(SWAY_CONFIG)
        self.spawn(["dbus-daemon", f"--config-file={bus}", "--nofork"], self.env, "bus.log")
        self.wait_for(lambda: (self.root / "rt" / "bus").exists(), "D-Bus", "bus.log")
        if A11Y_SERVICE.is_file():
            self.set_accessibility()
        self.spawn(["sway", "--config", str(config)], self.env, "sway.log")
        self.wait_for(lambda: self.display() and (self.root / "rt" / "sway").exists(),
                      "Sway", "sway.log")
        self.env["WAYLAND_DISPLAY"] = self.display()
        self.events = SwayEvents(self.root / "rt" / "sway")
        self.pointer = Pointer(self.root / "rt" / self.display())
        self.pointer.move(WIDTH - 1, HEIGHT - 1)

    def display(self) -> str:
        names = [path.name for path in (self.root / "rt").glob("wayland-*")
                 if not path.name.endswith(".lock")]
        return names[0] if names else ""

    @staticmethod
    def make_profile(base: Path) -> None:
        for path in profile_env(base).values():
            Path(path).mkdir(parents=True, exist_ok=True)

    def spawn(self, command: list[str], env: dict[str, str], log: str,
              folder: Path | None = None) -> tuple[subprocess.Popen, str]:
        """Starts a marked process outside the terminal's Ctrl+C group."""
        marker = uuid.uuid4().hex
        self.markers.append(marker)
        with (self.root / log).open("wb") as output:
            process = subprocess.Popen(
                command, env={**env, self.proc.MARKER: marker}, cwd=folder or self.root,
                stdin=subprocess.DEVNULL, stdout=output, stderr=output, start_new_session=True,
            )
        self.children.append(process)
        return process, marker

    def wait_for(self, ready, name: str, log: str) -> None:
        deadline = time.monotonic() + 10
        while not ready():
            if time.monotonic() > deadline or self.children[-1].poll() is not None:
                tail = (self.root / log).read_text(errors="replace").strip()[-400:]
                raise BenchError(f"the private {name} did not start: {tail}")
            time.sleep(0.02)

    def run(self, command: list[str], timeout: float = 15) -> bytes:
        try:
            done = subprocess.run(command, env=self.env, capture_output=True, timeout=timeout,
                                  stdin=subprocess.DEVNULL)
        except subprocess.TimeoutExpired as error:
            raise BenchError(f"{command[0]} did not finish within {timeout:g} s") from error
        if done.returncode:
            raise BenchError(f"{command[0]} failed: {done.stderr.decode(errors='replace').strip()}")
        return done.stdout

    def set_accessibility(self) -> None:
        """Sets what a screen reader would set, and reads it back."""
        wanted = "true" if self.accessibility else "false"
        call = ["dbus-send", "--session", "--print-reply", "--dest=org.a11y.Bus", "/org/a11y/bus"]
        status = ["string:org.a11y.Status", "string:IsEnabled"]
        self.run([*call, "org.freedesktop.DBus.Properties.Set", *status, f"variant:boolean:{wanted}"])
        reply = self.run([*call, "org.freedesktop.DBus.Properties.Get", *status])
        if f"boolean {wanted}".encode() not in reply:
            raise BenchError("could not set the accessibility state")

    def check_accessibility(self, app: App) -> None:
        """With accessibility on, the app has to appear in the list that screen readers use."""
        if not self.accessibility:
            return
        address = self.run(["dbus-send", "--session", "--print-reply=literal", "--dest=org.a11y.Bus",
                            "/org/a11y/bus", "org.a11y.Bus.GetAddress"]).decode().strip()
        deadline = time.monotonic() + 5
        while True:
            reply = self.run([
                "dbus-send", f"--bus={address}", "--print-reply", "--dest=org.a11y.atspi.Registry",
                "/org/a11y/atspi/accessible/root", "org.a11y.atspi.Accessible.GetChildren"])
            if accessible_apps(reply.decode()):
                return
            if time.monotonic() > deadline or app.process.poll() is not None:
                raise BenchError("the app did not turn on its accessibility support")
            time.sleep(0.1)

    # --- one app -----------------------------------------------------------------------

    def launch(self, exe: Path, base: Path, targets: list[Path], trace: bool = False) -> App:
        """Starts CresoEdit with the profile in `base` (its config must exist already). With
        `trace` its log has every message to and from Sway, with the time (`frame_times`)."""
        runtime = base / "rt"
        runtime.mkdir(mode=0o700)
        env = {
            **self.env,
            **profile_env(base),
            "XDG_RUNTIME_DIR": str(runtime),
            "WAYLAND_DISPLAY": str(self.root / "rt" / self.env["WAYLAND_DISPLAY"]),
            "PATH": str(self.root / "bin"),
            "SHELL": "/bin/sh",
            # Nothing listens there: requests fail at once instead of depending on the network.
            **{name: "http://127.0.0.1:9" for name in ("HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY")},
        }
        if trace:
            env["WAYLAND_DEBUG"] = "client"
        for name in ("SWAYSOCK", "NO_PROXY", "no_proxy", "https_proxy", "http_proxy", "all_proxy"):
            env.pop(name, None)
        # Windows of an earlier launch are gone, but their events may still be waiting.
        while self.events.message(time.monotonic() + 0.01):
            pass
        log = str((base / "app.log").relative_to(self.root))
        started = time.monotonic()
        # An empty folder: a launch without a project must not find the test files.
        process, marker = self.spawn([str(exe), *map(str, targets)], env, log, base / "home")
        return App(process, marker, base, started)

    def wait_for_window(self, app: App, timeout: float = 30) -> float:
        """Milliseconds from the launch until Sway shows the app's first window."""
        while time.monotonic() - app.started < timeout:
            found = self.events.message(time.monotonic() + 0.25)
            elapsed = (time.monotonic() - app.started) * 1000
            if found and found[1].get("change") == "new" \
                    and found[1].get("container", {}).get("pid") in self.pids(app):
                return elapsed
            if app.process.poll() is not None:
                raise BenchError(f"the app ended before its first window (exit code "
                                 f"{app.process.returncode}): {app.log_tail()}")
        raise BenchError(f"no window within {timeout:g} s: {app.log_tail()}")

    def pids(self, app: App) -> list[int]:
        return self.proc.marked_pids(app.marker, app.base)

    def memory(self, app: App) -> dict[str, float]:
        """MiB of PSS, its anonymous part, and graphics buffers of the app's processes."""
        pss = anonymous = 0
        drm = []
        pids = self.pids(app)
        if app.process.pid not in pids:
            raise BenchError(f"the app is no longer running: {app.log_tail()}")
        for pid in pids:
            try:
                text = Path(f"/proc/{pid}/smaps_rollup").read_text()
            except OSError as error:
                if pid == app.process.pid:
                    raise BenchError(f"could not read the app's memory: {error}") from error
                continue  # a helper that just ended
            total, part = parse_memory(text)
            pss, anonymous = pss + total, anonymous + part
            drm += fdinfos(pid)
        graphics = graphics_bytes(drm)
        result = {"pss": pss / 1024, "anon": anonymous / 1024}
        if sum(graphics.values()):
            result["graphics"] = sum(graphics.values()) / 2**20
            result["drivers"] = sorted(name for name, size in graphics.items() if size)
        return result

    def screenshot(self, region: tuple[int, int, int, int]) -> bytes:
        x, y, width, height = region
        return self.run(["grim", "-t", "ppm", "-g", f"{x},{y} {width}x{height}", "-"])

    def stop_app(self, app: App) -> None:
        self.stop([(app.marker, app.base)])
        app.process.wait()
        self.children.remove(app.process)
        self.markers.remove(app.marker)

    def stop(self, launches: list[tuple[str, Path]]) -> list[int]:
        """Ends all processes of these launches; returns those that survived."""
        def members() -> list[int]:
            return sorted({pid for launch in launches for pid in self.proc.marked_pids(*launch)})

        for number, patience in ((signal.SIGTERM, 3), (signal.SIGKILL, 5)):
            for pid in members():
                try:
                    os.kill(pid, number)
                except OSError:
                    pass
            deadline = time.monotonic() + patience
            while time.monotonic() < deadline:
                for child in self.children:
                    child.poll()
                if not members():
                    return []
                time.sleep(0.05)
        return members()

    def close(self) -> None:
        """Stops everything and deletes the folder. A second Ctrl+C cannot cut this short."""
        if self.root is None:
            return
        numbers = (signal.SIGINT, signal.SIGTERM, signal.SIGHUP)
        handlers = [signal.signal(number, signal.SIG_IGN) for number in numbers]
        try:
            for connection in (self.events, self.pointer):
                if connection:
                    connection.close()
            left = self.stop([(marker, self.root) for marker in self.markers])
            shutil.rmtree(self.root, ignore_errors=True)
            if left or self.root.exists():
                raise BenchError(f"could not clean up: processes {left}, folder {self.root}")
            self.root = None
        finally:
            for number, handler in zip(numbers, handlers):
                signal.signal(number, handler)
