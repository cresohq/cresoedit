"""Windows backend of bench-editors.py (loaded with runpy; do not run directly).

Every launch starts suspended inside its own Job Object, so every process it starts belongs to the
job. A process that breaks away (Chromium starts some helpers outside the job) still counts when
its command line names the launch's profile folder, as on Linux, and so do the children of every
member. Only these processes are ever stopped, and the job is closed with kill-on-close.

Isolation: Electron editors get `--user-data-dir` and `--extensions-dir`, which also gives them
their own single-instance lock. Zed gets `--user-data-dir`, the others their own `APPDATA` and
`LOCALAPPDATA`; both are skipped while the user runs them, because their launch would hand its
window to that instance (checked for Zed 1.33). CresoEdit is only launched when the build knows `CRESO_DEBUG_PROFILE`
(release builds read the real `%APPDATA%` through the Known Folder API and cannot be isolated);
attach mode measures any build.

Windows start minimized without focus (`SW_SHOWMINNOACTIVE`). Startup ends when a visible
top-level window of the launch exists. Memory is the summed private working set (Task Manager's
"Memory" column, `PROCESS_MEMORY_COUNTERS_EX2.PrivateWorkingSetSize`); the working set is reported
as well. Idle CPU comes from `GetProcessTimes`.

Every Win32 call sits in a small function below `# --- Win32`, so the tests can replace them on any
system. The bench script passes in `Result`, `log`, `med1`, `markdown`, `parse_app_overrides`,
`ROOT`, `OPEN_FILE`, and `SETUP_DONE` with `init_globals`.
"""

from __future__ import annotations

import json
import ntpath
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import time
from dataclasses import asdict, dataclass
from pathlib import Path

PROFILE_VARIABLE = b"CRESO_DEBUG_PROFILE"
FILETIME_PER_SECOND = 10_000_000
UNIX_EPOCH_AS_FILETIME = 116_444_736_000_000_000
# Hardware strings of common hypervisors (lowercase), for the machine label.
HYPERVISORS = ("vmware", "virtualbox", "qemu", "kvm", "parallels", "xen", "bochs", "virtual machine")
KINDS = {"code": "electron", "cursor": "electron", "zed": "zed", "sublime": "sublime", "creso": "native"}
# Kinds whose launch cannot reach an instance the user runs: their profile gives them their own
# single-instance lock (CresoEdit only once `launch_blocker` found the profile variable). Zed is
# not one of them: on Windows it hands a launch with its own `--user-data-dir` to a running Zed.
OWN_INSTANCE = {"electron", "native"}


@dataclass
class WindowsEditor:
    name: str
    kind: str  # "electron", "zed", "sublime", "native" (CresoEdit), "other"
    candidates: tuple[str, ...]  # paths with %VARIABLES%
    exe: Path | None = None


def default_editors() -> list[WindowsEditor]:
    return [
        WindowsEditor("Visual Studio Code", "electron", (
            r"%LOCALAPPDATA%\Programs\Microsoft VS Code\Code.exe",
            r"%ProgramFiles%\Microsoft VS Code\Code.exe",
        )),
        WindowsEditor("Cursor", "electron", (
            r"%LOCALAPPDATA%\Programs\cursor\Cursor.exe", r"%ProgramFiles%\cursor\Cursor.exe",
        )),
        WindowsEditor("Zed", "zed", (
            r"%LOCALAPPDATA%\Programs\Zed\Zed.exe", r"%ProgramFiles%\Zed\Zed.exe",
        )),
        WindowsEditor("Sublime Text", "sublime", (r"%ProgramFiles%\Sublime Text\sublime_text.exe",)),
    ]


def cresoedit() -> WindowsEditor:
    return WindowsEditor("CresoEdit", "native", (r"%LOCALAPPDATA%\Programs\CresoEdit\cresoedit.exe",))


def resolve(candidate: str) -> Path | None:
    path = Path(os.path.expandvars(candidate))
    return path if "%" not in str(path) and path.is_file() else None


def select_editors(editors: list[WindowsEditor], overrides: dict[str, Path]) -> list[WindowsEditor]:
    """Fills in each editor's executable; overrides win and may add editors not in the list."""
    known = {editor.name.lower(): editor for editor in editors}
    for name, path in overrides.items():
        if name not in known:
            kind = next((k for key, k in KINDS.items() if key in name), "other")
            known[name] = WindowsEditor(name.title() if name.islower() else name, kind, ())
        known[name].exe = path
    for editor in known.values():
        if editor.exe is None:
            editor.exe = next((p for p in map(resolve, editor.candidates) if p), None)
    return [editor for editor in known.values() if editor.exe is not None]


# --- processes and launches (pure) -------------------------------------------------------------

@dataclass(frozen=True)
class Proc:
    pid: int
    parent: int
    created: int  # FILETIME; 0 when the process could not be opened
    exe: str  # full image path; "" when the process could not be opened
    cpu: int  # kernel + user time in 100 ns units

    @property
    def identity(self) -> tuple[int, int]:
        return self.pid, self.created


def same_path(a: str | Path, b: str | Path) -> bool:
    """Windows path equality (case and `/` ignored), with the same result on every system."""
    return bool(str(a)) and bool(str(b)) and \
        ntpath.normcase(ntpath.normpath(str(a))) == ntpath.normcase(ntpath.normpath(str(b)))


def belongs(cmdline: str | None, folder: Path) -> bool:
    """The command line names the launch's profile folder. The trailing separator keeps `…\\Zed-s1`
    from matching `…\\Zed-s10\\…`; Windows paths ignore case and accept `/`."""
    if not cmdline:
        return False
    needle = str(folder).replace("/", "\\").rstrip("\\").lower() + "\\"
    return needle in cmdline.replace("/", "\\").lower()


def with_children(members: set[int], table: dict[int, Proc]) -> set[int]:
    """Members plus their descendants. Windows reuses process IDs and keeps a dead parent's ID in
    its children, so a child counts only when it started after its parent."""
    result, changed = set(members), True
    while changed:
        changed = False
        for pid, proc in table.items():
            parent = table.get(proc.parent)
            if (pid not in result and proc.parent in result and parent is not None
                    and proc.created and parent.created and proc.created >= parent.created):
                result.add(pid)
                changed = True
    return result


def launch_members(job: list[int], table: dict[int, Proc], cmdline, folder: Path, since: int) -> list[int]:
    """Processes of one launch: the job's members, processes started since the launch whose command
    line names its profile folder (the fallback for processes that left the job), and children."""
    members = set(job)
    for pid, proc in table.items():
        if pid not in members and proc.created >= since and belongs(cmdline(pid), folder):
            members.add(pid)
    return sorted(with_children(members, table))


def running_from(table: dict[int, Proc], exe: Path) -> list[int]:
    return sorted(pid for pid, proc in table.items() if same_path(proc.exe, exe))


def attach_tree(table: dict[int, Proc], exe: Path) -> list[int]:
    """Processes of a running editor: its executable plus their children."""
    return sorted(with_children(set(running_from(table, exe)), table))


def idle_cpu_percent(before: dict[tuple[int, int], int], after: dict[tuple[int, int], int],
                     seconds: float) -> float:
    """CPU time of processes present in both samples, in percent of one core."""
    used = sum(after[key] - before[key] for key in after if key in before)
    return max(0.0, used / FILETIME_PER_SECOND / seconds * 100)


def cpu_by_identity(table: dict[int, Proc], pids: list[int]) -> dict[tuple[int, int], int]:
    return {table[pid].identity: table[pid].cpu for pid in pids if pid in table and table[pid].created}


def has_window(windows: list[tuple[int, int]], pids) -> bool:
    members = set(pids)
    return any(pid in members for _, pid in windows)


def honors_profile(exe: Path, chunk: int = 1 << 20) -> bool:
    """Whether a CresoEdit executable reads `CRESO_DEBUG_PROFILE` (only builds with debug
    assertions contain the name; a release build has no isolated profile on Windows)."""
    overlap = len(PROFILE_VARIABLE) - 1
    tail = b""
    with exe.open("rb") as handle:
        while block := handle.read(chunk):
            if PROFILE_VARIABLE in tail + block:
                return True
            tail = block[-overlap:]
    return False


def launch_blocker(editor: WindowsEditor, table: dict[int, Proc], honors=honors_profile) -> str:
    """Why launching this editor could touch the user's own editor or profile; "" when it is safe."""
    if editor.kind == "native" and not honors(editor.exe):
        return ("this build has no isolated profile (release builds read the real %APPDATA%), so "
                "it is not launched; measure it with --attach, or pass --app with a build that has "
                "debug assertions (docs/performance.md)")
    if editor.kind not in OWN_INSTANCE and running_from(table, editor.exe):
        return "already running - skipped, so the launch cannot hand its window to it"
    return ""


def make_profile(base: Path, kind: str) -> dict[str, str]:
    """Throwaway profile folders and editor settings; returns the environment changes."""
    for sub in ("appdata", "localappdata", "user-data", "extensions", "zed", "creso"):
        (base / sub).mkdir(parents=True, exist_ok=True)
    if kind == "native":
        # CresoEdit: skip the first-run setup, so the window shows the project like other editors.
        (base / "creso" / "cresoedit").mkdir(exist_ok=True)
        (base / "creso" / "cresoedit" / "config.toml").write_text(SETUP_DONE, encoding="utf-8")
    if kind == "zed":
        (base / "zed" / "config").mkdir(exist_ok=True)
        (base / "zed" / "config" / "settings.json").write_text(json.dumps({
            "auto_update": False, "telemetry": {"diagnostics": False, "metrics": False},
        }), encoding="utf-8")
    if kind == "electron":
        (base / "user-data" / "User").mkdir(exist_ok=True)
        (base / "user-data" / "User" / "settings.json").write_text(json.dumps({
            "update.mode": "none", "telemetry.telemetryLevel": "off", "workbench.startupEditor": "none",
        }), encoding="utf-8")
        return {}
    env = {"APPDATA": str(base / "appdata"), "LOCALAPPDATA": str(base / "localappdata")}
    if kind == "native":
        env["CRESO_DEBUG_PROFILE"] = str(base / "creso")
    return env


def launch_command(editor: WindowsEditor, base: Path, project: Path, open_file: str) -> list[str]:
    target = [str(project), str(project / open_file)]
    exe = str(editor.exe)
    if editor.kind == "electron":
        return [
            exe, f"--user-data-dir={base / 'user-data'}", f"--extensions-dir={base / 'extensions'}",
            "--disable-extensions", "--skip-welcome", "--skip-release-notes",
            "--disable-workspace-trust", "--new-window", *target,
        ]
    if editor.kind == "zed":
        return [exe, "--user-data-dir", str(base / "zed"), *target]
    if editor.kind == "sublime":
        return [exe, "--safe-mode", *target]
    return [exe, *target]


def app_folder(exe: Path) -> Path:
    """What an editor ships in, for its size: its own folder (the install folder for `bin\\`), or
    only the executable when it sits in a Cargo profile folder (any target dir, slot, or triple)."""
    if (exe.parent / ".cargo-lock").is_file():  # Cargo's lock in every profile folder
        return exe
    return exe.parent.parent if exe.parent.name.lower() == "bin" else exe.parent


def size_mib(path: Path) -> float:
    if path.is_file():
        return path.stat().st_size / 2**20
    total = 0
    for folder, _, files in os.walk(path):
        for name in files:
            try:
                total += os.path.getsize(os.path.join(folder, name))
            except OSError:
                pass
    return total / 2**20


def format_version(most: int, least: int) -> str:
    parts = [most >> 16, most & 0xFFFF, least >> 16, least & 0xFFFF]
    return ".".join(map(str, parts if parts[3] else parts[:3]))


def windows_name(build: str, display: str) -> str:
    major = "11" if build.isdigit() and int(build) >= 22000 else "10"
    return f"Windows {major} {display} (build {build})".replace("  ", " ")


def vm_hint(manufacturer: str, product: str) -> bool:
    text = f"{manufacturer} {product}".lower()
    return any(name in text for name in HYPERVISORS)


def filetime_now() -> int:
    return int(time.time() * FILETIME_PER_SECOND) + UNIX_EPOCH_AS_FILETIME


# --- Win32 ---------------------------------------------------------------------------------------

_API = None

PROCESS_TERMINATE = 0x0001
PROCESS_VM_READ = 0x0010
PROCESS_SET_QUOTA = 0x0100
PROCESS_SUSPEND_RESUME = 0x0800
PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
CREATE_SUSPENDED = 0x00000004
CREATE_NO_WINDOW = 0x08000000
SW_SHOWMINNOACTIVE = 7
WM_CLOSE = 0x0010
JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE = 0x2000


def api():
    """ctypes prototypes and structures, built on first use so this file imports on any system."""
    global _API
    if _API is not None:
        return _API
    import ctypes
    from ctypes import wintypes as w

    def proto(fn, res, *args):
        fn.restype, fn.argtypes = res, list(args)
        return fn

    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    user = ctypes.WinDLL("user32", use_last_error=True)
    nt = ctypes.WinDLL("ntdll")
    ver = ctypes.WinDLL("version", use_last_error=True)
    H, D, P, U64 = w.HANDLE, w.DWORD, ctypes.c_void_p, ctypes.c_uint64

    class ProcessEntry(ctypes.Structure):
        _fields_ = [("size", D), ("usage", D), ("pid", D), ("heap", ctypes.c_size_t),
                    ("module", D), ("threads", D), ("parent", D), ("priority", ctypes.c_long),
                    ("flags", D), ("exe", ctypes.c_wchar * 260)]

    class BasicLimit(ctypes.Structure):
        _fields_ = [("user_time", ctypes.c_int64), ("job_time", ctypes.c_int64), ("flags", D),
                    ("min_ws", ctypes.c_size_t), ("max_ws", ctypes.c_size_t), ("processes", D),
                    ("affinity", ctypes.c_size_t), ("priority", D), ("scheduling", D)]

    class ExtendedLimit(ctypes.Structure):
        _fields_ = [("basic", BasicLimit), ("io", U64 * 6), ("process_memory", ctypes.c_size_t),
                    ("job_memory", ctypes.c_size_t), ("peak_process", ctypes.c_size_t),
                    ("peak_job", ctypes.c_size_t)]

    class MemoryCounters(ctypes.Structure):  # PROCESS_MEMORY_COUNTERS_EX2
        _fields_ = [("cb", D), ("faults", D)] + [(name, ctypes.c_size_t) for name in (
            "peak_ws", "ws", "peak_paged", "paged", "peak_nonpaged", "nonpaged", "pagefile",
            "peak_pagefile", "private", "private_ws")] + [("shared_commit", U64)]

    class MemoryStatus(ctypes.Structure):
        _fields_ = [("length", D), ("load", D)] + [(f"v{i}", U64) for i in range(7)]

    enum_proc = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    _API = {
        "ctypes": ctypes, "w": w, "ProcessEntry": ProcessEntry, "ExtendedLimit": ExtendedLimit,
        "MemoryCounters": MemoryCounters, "MemoryStatus": MemoryStatus, "enum_proc": enum_proc,
        "OpenProcess": proto(k32.OpenProcess, H, D, w.BOOL, D),
        "CloseHandle": proto(k32.CloseHandle, w.BOOL, H),
        "CreateJobObjectW": proto(k32.CreateJobObjectW, H, P, w.LPCWSTR),
        "SetInformationJobObject": proto(k32.SetInformationJobObject, w.BOOL, H, ctypes.c_int, P, D),
        "AssignProcessToJobObject": proto(k32.AssignProcessToJobObject, w.BOOL, H, H),
        "QueryInformationJobObject": proto(
            k32.QueryInformationJobObject, w.BOOL, H, ctypes.c_int, P, D, ctypes.POINTER(D)),
        "TerminateJobObject": proto(k32.TerminateJobObject, w.BOOL, H, ctypes.c_uint),
        "TerminateProcess": proto(k32.TerminateProcess, w.BOOL, H, ctypes.c_uint),
        "GetProcessTimes": proto(k32.GetProcessTimes, w.BOOL, H, *[ctypes.POINTER(U64)] * 4),
        "QueryFullProcessImageNameW": proto(
            k32.QueryFullProcessImageNameW, w.BOOL, H, D, w.LPWSTR, ctypes.POINTER(D)),
        "GetProcessMemoryInfo": proto(k32.K32GetProcessMemoryInfo, w.BOOL, H, P, D),
        "CreateToolhelp32Snapshot": proto(k32.CreateToolhelp32Snapshot, H, D, D),
        "Process32FirstW": proto(k32.Process32FirstW, w.BOOL, H, ctypes.POINTER(ProcessEntry)),
        "Process32NextW": proto(k32.Process32NextW, w.BOOL, H, ctypes.POINTER(ProcessEntry)),
        "GlobalMemoryStatusEx": proto(k32.GlobalMemoryStatusEx, w.BOOL, ctypes.POINTER(MemoryStatus)),
        "NtResumeProcess": proto(nt.NtResumeProcess, ctypes.c_long, H),
        "NtQueryInformationProcess": proto(
            nt.NtQueryInformationProcess, ctypes.c_long, H, ctypes.c_int, P, ctypes.c_ulong,
            ctypes.POINTER(ctypes.c_ulong)),
        "EnumWindows": proto(user.EnumWindows, w.BOOL, enum_proc, w.LPARAM),
        "IsWindowVisible": proto(user.IsWindowVisible, w.BOOL, w.HWND),
        "GetWindow": proto(user.GetWindow, w.HWND, w.HWND, ctypes.c_uint),
        "GetWindowLongPtrW": proto(user.GetWindowLongPtrW, ctypes.c_ssize_t, w.HWND, ctypes.c_int),
        "GetWindowThreadProcessId": proto(user.GetWindowThreadProcessId, D, w.HWND, ctypes.POINTER(D)),
        "PostMessageW": proto(user.PostMessageW, w.BOOL, w.HWND, ctypes.c_uint, w.WPARAM, w.LPARAM),
        "GetFileVersionInfoSizeW": proto(ver.GetFileVersionInfoSizeW, D, w.LPCWSTR, ctypes.POINTER(D)),
        "GetFileVersionInfoW": proto(ver.GetFileVersionInfoW, w.BOOL, w.LPCWSTR, D, D, P),
        "VerQueryValueW": proto(
            ver.VerQueryValueW, w.BOOL, P, w.LPCWSTR, ctypes.POINTER(P), ctypes.POINTER(ctypes.c_uint)),
    }
    return _API


def win_error(name: str) -> OSError:
    ctypes = api()["ctypes"]
    code = ctypes.get_last_error()
    return OSError(code, f"{name} failed: {ctypes.FormatError(code).strip()}")


def open_process(pid: int, access: int):
    return api()["OpenProcess"](access, False, pid) or None


def close(handle) -> None:
    if handle:
        api()["CloseHandle"](handle)


def job_create():
    a = api()
    job = a["CreateJobObjectW"](None, None)
    if not job:
        raise win_error("CreateJobObjectW")
    info = a["ExtendedLimit"]()
    info.basic.flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    if not a["SetInformationJobObject"](job, 9, a["ctypes"].byref(info), a["ctypes"].sizeof(info)):
        close(job)
        raise win_error("SetInformationJobObject")
    return job


def job_start(job, pid: int) -> None:
    """Puts a suspended process into the job and lets it run."""
    a = api()
    handle = open_process(pid, PROCESS_SET_QUOTA | PROCESS_TERMINATE | PROCESS_SUSPEND_RESUME)
    if handle is None:
        raise win_error("OpenProcess")
    try:
        if not a["AssignProcessToJobObject"](job, handle):
            raise win_error("AssignProcessToJobObject")
        if a["NtResumeProcess"](handle) < 0:
            raise OSError("NtResumeProcess failed")
    finally:
        close(handle)


def job_pids(job) -> list[int]:
    a, ctypes = api(), api()["ctypes"]
    count = 4096

    class IdList(ctypes.Structure):
        _fields_ = [("assigned", ctypes.c_uint32), ("listed", ctypes.c_uint32),
                    ("ids", ctypes.c_size_t * count)]

    ids = IdList()
    if not a["QueryInformationJobObject"](job, 3, ctypes.byref(ids), ctypes.sizeof(ids), None):
        return []
    return [int(ids.ids[i]) for i in range(min(ids.listed, count))]


def job_close(job, terminate: bool = True) -> None:
    if terminate:
        api()["TerminateJobObject"](job, 1)
    close(job)


def process_info(pid: int) -> tuple[str, int, int]:
    """(image path, creation FILETIME, CPU time) of a process, or ("", 0, 0) when it is closed to us."""
    a, ctypes = api(), api()["ctypes"]
    handle = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)
    if handle is None:
        return "", 0, 0
    try:
        size = a["w"].DWORD(32768)
        buffer = ctypes.create_unicode_buffer(size.value)
        exe = buffer.value if a["QueryFullProcessImageNameW"](handle, 0, buffer, ctypes.byref(size)) else ""
        created, ended, kernel, user = (ctypes.c_uint64() for _ in range(4))
        if not a["GetProcessTimes"](handle, *(ctypes.byref(v) for v in (created, ended, kernel, user))):
            return exe, 0, 0
        return exe, created.value, kernel.value + user.value
    finally:
        close(handle)


def process_table() -> dict[int, Proc]:
    a, ctypes = api(), api()["ctypes"]
    snapshot = a["CreateToolhelp32Snapshot"](0x2, 0)  # TH32CS_SNAPPROCESS
    if not snapshot or snapshot == ctypes.c_void_p(-1).value:
        raise win_error("CreateToolhelp32Snapshot")
    parents = {}
    try:
        entry = a["ProcessEntry"]()
        entry.size = ctypes.sizeof(entry)
        ok = a["Process32FirstW"](snapshot, ctypes.byref(entry))
        while ok:
            parents[int(entry.pid)] = int(entry.parent)
            ok = a["Process32NextW"](snapshot, ctypes.byref(entry))
    finally:
        close(snapshot)
    table = {}
    for pid, parent in parents.items():
        if pid:
            exe, created, cpu = process_info(pid)
            table[pid] = Proc(pid, parent, created, exe, cpu)
    return table


def command_line(pid: int) -> str | None:
    a, ctypes = api(), api()["ctypes"]
    handle = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)
    if handle is None:
        return None
    try:
        needed = ctypes.c_ulong(0)
        a["NtQueryInformationProcess"](handle, 60, None, 0, ctypes.byref(needed))
        if not needed.value:
            return None
        buffer = ctypes.create_string_buffer(needed.value)
        if a["NtQueryInformationProcess"](handle, 60, buffer, needed, ctypes.byref(needed)) < 0:
            return None
        length = int.from_bytes(buffer.raw[:2], "little")  # UNICODE_STRING.Length in bytes
        address = ctypes.c_void_p.from_buffer(buffer, 8).value
        return ctypes.wstring_at(address, length // 2) if address else ""
    finally:
        close(handle)


def memory_counters(pid: int) -> tuple[int, int] | None:
    """(private working set, working set) in bytes."""
    a, ctypes = api(), api()["ctypes"]
    handle = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ) \
        or open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)
    if handle is None:
        return None
    try:
        counters = a["MemoryCounters"]()
        counters.cb = ctypes.sizeof(counters)
        if not a["GetProcessMemoryInfo"](handle, ctypes.byref(counters), counters.cb):
            return None
        return counters.private_ws, counters.ws
    finally:
        close(handle)


def visible_windows() -> list[tuple[int, int]]:
    """(window, process ID) of every visible, unowned top-level window that is not a tool window
    (a minimized window counts)."""
    a, ctypes = api(), api()["ctypes"]
    found = []

    def visit(hwnd, _):
        if a["IsWindowVisible"](hwnd) and not a["GetWindow"](hwnd, 4) \
                and not a["GetWindowLongPtrW"](hwnd, -20) & 0x80:  # GW_OWNER, GWL_EXSTYLE, tool window
            pid = a["w"].DWORD()
            a["GetWindowThreadProcessId"](hwnd, ctypes.byref(pid))
            found.append((hwnd, pid.value))
        return True

    a["EnumWindows"](a["enum_proc"](visit), 0)
    return found


def close_window(hwnd) -> None:
    api()["PostMessageW"](hwnd, WM_CLOSE, 0, 0)


def terminate(proc: Proc) -> None:
    """Ends a process only while its ID still belongs to the same process."""
    handle = open_process(proc.pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION)
    if handle is None:
        return
    try:
        if process_info(proc.pid)[1] == proc.created:
            api()["TerminateProcess"](handle, 1)
    finally:
        close(handle)


def file_version(path: Path) -> str:
    a, ctypes = api(), api()["ctypes"]
    size = a["GetFileVersionInfoSizeW"](str(path), None)
    if not size:
        return "?"
    data = ctypes.create_string_buffer(size)
    pointer, length = ctypes.c_void_p(), ctypes.c_uint()
    if not a["GetFileVersionInfoW"](str(path), 0, size, data) or \
            not a["VerQueryValueW"](data, "\\", ctypes.byref(pointer), ctypes.byref(length)):
        return "?"
    fixed = (ctypes.c_uint32 * 4).from_address(pointer.value + 8)  # file version after 2 DWORDs
    return format_version(fixed[0], fixed[1])


def registry(path: str, name: str) -> str:
    import winreg
    try:
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, path) as key:
            return str(winreg.QueryValueEx(key, name)[0]).strip()
    except OSError:
        return ""


def machine_label() -> str:
    a, ctypes = api(), api()["ctypes"]
    status = a["MemoryStatus"]()
    status.length = ctypes.sizeof(status)
    memory = status.v0 if a["GlobalMemoryStatusEx"](ctypes.byref(status)) else 0
    cpu = registry(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString")
    current = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"
    system = windows_name(registry(current, "CurrentBuild"), registry(current, "DisplayVersion"))
    bios = r"HARDWARE\DESCRIPTION\System\BIOS"
    label = f"{cpu or 'unknown CPU'}, {round(memory / 2**30)} GB RAM, {system}"
    if vm_hint(registry(bios, "SystemManufacturer"), registry(bios, "SystemProductName")):
        label += ", virtual machine (GPU-dependent numbers are not representative)"
    return label


# --- one launch ----------------------------------------------------------------------------------

@dataclass
class Launch:
    proc: subprocess.Popen
    job: object
    folder: Path
    since: int
    start: float


def start(editor: WindowsEditor, base: Path, project: Path, open_file: str) -> Launch:
    env = {**os.environ, **make_profile(base, editor.kind)}
    job = job_create()
    since = filetime_now() - FILETIME_PER_SECOND
    info = subprocess.STARTUPINFO(dwFlags=subprocess.STARTF_USESHOWWINDOW, wShowWindow=SW_SHOWMINNOACTIVE)
    began = time.monotonic()
    try:
        proc = subprocess.Popen(
            launch_command(editor, base, project, open_file), env=env, cwd=project,
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            creationflags=CREATE_SUSPENDED | CREATE_NO_WINDOW, startupinfo=info,
        )
    except OSError:
        job_close(job)
        raise
    try:
        job_start(job, proc.pid)
    except OSError:
        proc.kill()
        job_close(job)
        raise
    return Launch(proc, job, base, since, began)


def members(launch: Launch) -> list[int]:
    return launch_members(job_pids(launch.job), process_table(), command_line, launch.folder, launch.since)


def wait_for_window(launch: Launch, timeout: float) -> float | None:
    """Milliseconds from the launch until a visible top-level window of the launch exists. The
    job's own members are checked on every poll; the slower full attribution every 250 ms."""
    last_full = 0.0
    while (now := time.monotonic()) - launch.start < timeout:
        windows = visible_windows()
        if has_window(windows, job_pids(launch.job)):
            return (now - launch.start) * 1000
        if now - last_full >= 0.25:
            last_full = now
            pids = members(launch)
            if has_window(windows, pids):
                return (now - launch.start) * 1000
            if not pids and launch.proc.poll() is not None:
                return None
        time.sleep(0.01)
    return None


def stop(launch: Launch) -> None:
    """Asks the launch's windows to close, then ends what is left of the launch, and only that."""
    pids = set(members(launch))
    for hwnd, pid in visible_windows():
        if pid in pids:
            close_window(hwnd)
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline and members(launch):
        time.sleep(0.2)
    api()["TerminateJobObject"](launch.job, 1)
    table = process_table()
    for pid in members(launch):
        if pid in table:
            terminate(table[pid])
    try:
        launch.proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        pass
    job_close(launch.job, terminate=False)
    time.sleep(1.0)


def memory_mib(pids: list[int]) -> tuple[float, float, int]:
    """(private working set, working set, processes whose memory could not be read)."""
    private = working = unreadable = 0
    for pid in pids:
        counters = memory_counters(pid)
        if counters:
            private, working = private + counters[0], working + counters[1]
        else:
            unreadable += 1
    return private / 2**20, working / 2**20, unreadable


def no_window(launch: Launch, timeout: float, run: int) -> str:
    if launch.proc.poll() is not None:
        return f"exited without a window (run {run}); did it hand the launch to another instance?"
    return f"no window within {timeout}s (run {run})"


def bench_editor(editor: WindowsEditor, args, work: Path, project: Path, open_file: str):
    res = Result(editor.name, file_version(editor.exe), round(size_mib(app_folder(editor.exe)), 1))
    res.error = launch_blocker(editor, process_table())
    if res.error:
        log(f"  ! {editor.name}: {res.error}")
        return res
    for i in range(args.runs + 1):
        base = work / "p" / f"{editor.name.replace(' ', '')[:12]}-s{i}"
        launch = start(editor, base, project, open_file)
        try:
            elapsed = wait_for_window(launch, args.timeout)
            if elapsed is None:
                res.error = no_window(launch, args.timeout, i)
                log(f"  ! {editor.name}: {res.error}")
                return res
            if i == 0:
                log(f"  warm-up: {elapsed:.0f} ms (discarded)")
                time.sleep(args.warmup_settle)
            else:
                res.startup_ms.append(int(elapsed))
                log(f"  startup {i}/{args.runs}: {elapsed:.0f} ms")
        finally:
            stop(launch)
            remove_tree(base)
    for i in range(args.mem_runs):
        base = work / "p" / f"{editor.name.replace(' ', '')[:12]}-m{i}"
        launch = start(editor, base, project, open_file)
        try:
            if wait_for_window(launch, args.timeout) is None:
                res.error = "no window during memory run"
                return res
            time.sleep(args.settle)
            table = process_table()
            pids = members(launch)
            private, working, unreadable = memory_mib(pids)
            if unreadable or not pids:
                res.error = f"memory of {unreadable} of {len(pids)} processes could not be read"
                log(f"  ! {editor.name}: {res.error}")
                return res
            res.processes.append(len(pids))
            res.footprint_mib.append(round(private, 1))
            res.rss_mib.append(round(working, 1))
            before = cpu_by_identity(table, pids)
            time.sleep(args.idle)
            after = cpu_by_identity(process_table(), members(launch))
            res.idle_cpu.append(round(idle_cpu_percent(before, after, args.idle), 1))
            log(
                f"  memory {i + 1}/{args.mem_runs}: {res.footprint_mib[-1]} MiB private working set, "
                f"{res.rss_mib[-1]} MiB working set, {res.processes[-1]} processes, "
                f"{res.idle_cpu[-1]}% idle CPU"
            )
        finally:
            stop(launch)
            remove_tree(base)
    return res


# --- attach mode ---------------------------------------------------------------------------------

def attach_report(results: list[dict], scenario: str, machine: str, idle: float) -> str:
    lines = [
        f"Running editor comparison - {time.strftime('%Y-%m-%d')}, {machine}", "",
        f"Scenario (operator supplied): {scenario}", "",
        "| Editor | Version | Memory (private working set, median) | Working set (median) | Samples "
        "| Idle CPU (median) |",
        "| --- | --- | ---: | ---: | ---: | ---: |",
    ]
    for result in results:
        found = [s for s in result["samples"] if s["private_ws_mib"] is not None]
        lines.append(
            f"| {result['name']} | {result['version']} | {med1([s['private_ws_mib'] for s in found])} MiB "
            f"| {med1([s['working_set_mib'] for s in found])} MiB | {len(found)}/{len(result['samples'])} "
            f"| {med1([s['idle_cpu_percent'] for s in found])} % |"
        )
    lines += ["", f"Private working set (Task Manager's Memory column) and working set of each running "
              f"editor's process tree in MiB; idle CPU over {idle:g} s per sample (100 % = one core). "
              "Samples are 20 s apart."]
    return "\n".join(lines) + "\n"


def attach(editors: list[WindowsEditor], args, machine: str) -> tuple[str, dict]:
    results = []
    for editor in editors:
        samples = []
        for index in range(3):
            if index:
                time.sleep(max(0.0, 20 - args.idle))
            table = process_table()
            pids = attach_tree(table, editor.exe)
            private, working, unreadable = memory_mib(pids)
            before = cpu_by_identity(table, pids)
            time.sleep(args.idle)
            after = cpu_by_identity(process_table(), pids)
            complete = bool(pids) and not unreadable
            samples.append({
                "pids": pids,
                "unreadable": unreadable,
                "private_ws_mib": round(private, 1) if complete else None,
                "working_set_mib": round(working, 1) if complete else None,
                "idle_cpu_percent": round(idle_cpu_percent(before, after, args.idle), 1) if complete else None,
            })
            log(f"{editor.name} sample {index + 1}/3: {len(pids)} processes, {private:.1f} MiB private")
        results.append({"name": editor.name, "version": file_version(editor.exe), "samples": samples})
    report = attach_report(results, args.scenario, machine, args.idle)
    return report, {"machine": machine, "scenario": args.scenario, "memory": "private working set",
                    "results": results}


def remove_tree(path: Path) -> None:
    """Deletes a folder, also Git's read-only object files (plain `rmtree` skips them on Windows)."""
    def writable_again(function, name, _):
        try:
            os.chmod(name, stat.S_IWRITE)
            function(name)
        except OSError:
            pass

    if sys.version_info >= (3, 12):
        shutil.rmtree(path, onexc=writable_again)
    else:
        shutil.rmtree(path, onerror=writable_again)


def write_text(path: Path, text: str) -> None:
    path.write_text(text, encoding="utf-8")


def main(args, parser) -> int:
    """The Windows run of `bench-editors.py`."""
    try:
        overrides = parse_app_overrides(args.app)
    except ValueError as error:
        parser.error(str(error))
    editors = default_editors()
    if args.include_cresoedit or args.attach:
        editors.append(cresoedit())
    editors = select_editors(editors, overrides)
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
    machine = machine_label()
    if args.attach:
        report, data = attach(editors, args, machine)
        path = args.out / f"attach-{stamp}"
        write_text(path.with_suffix(".md"), report)
        write_text(path.with_suffix(".json"), json.dumps(data, indent=2) + "\n")
        sys.stdout.write(report)
        log(f"Wrote {path}.md and {path}.json")
        return int(any(all(s["private_ws_mib"] is None for s in r["samples"]) for r in data["results"]))

    work = Path(tempfile.mkdtemp(prefix="bench-editors-"))
    results = []
    try:
        project = work / "project"
        subprocess.run(["git", "clone", "--quiet", "--depth", "1", ROOT.as_uri(), str(project)], check=True)
        log(f"Machine: {machine}")
        log(f"Project: shallow clone of {ROOT.name} in {project}")
        for ed in editors:
            log(f"==> {ed.name} ({ed.exe})")
            results.append(bench_editor(ed, args, work, project, OPEN_FILE))
    finally:
        remove_tree(work)
    md = markdown(results, args, machine, memory="Memory (private working set)", rss="Working set")
    md += ("\nOn Windows, memory is the summed private working set of the launch's processes (Task "
           "Manager's Memory column). Windows are asked to start minimized without focus; editors "
           "that ignore it (VS Code, Zed, CresoEdit) open a normal window.\n")
    write_text(args.out / f"editors-{stamp}.md", md)
    write_text(args.out / f"editors-{stamp}.json", json.dumps(
        {"machine": machine, "memory": "private working set",
         "args": {k: str(v) for k, v in vars(args).items()},
         "results": [asdict(r) for r in results]},
        indent=2,
    ))
    sys.stdout.write(md)
    log(f"Wrote {args.out / f'editors-{stamp}.md'}")
    return int(any(r.error for r in results))
