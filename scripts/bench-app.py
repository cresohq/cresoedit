#!/usr/bin/env python3
"""Measures two CresoEdit builds against each other on Linux and prints a table.

    python3 -I scripts/bench-app.py BEFORE AFTER [--runs N] [--scenario NAME] [--json FILE]

BEFORE and AFTER are `cresoedit` programs, best release builds. Every launch gets a throwaway
profile and opens in a private headless Sway, so nothing appears on the desktop, a locked screen
does not matter, and an open CresoEdit is not touched. See docs/performance.md.
"""

from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import os
import shutil
import signal
import statistics
import subprocess
import sys
import time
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
BenchError = desk.BenchError

BUILDS = ("before", "after")
SETTLE = 5.0  # seconds from the first window until memory is read; it is flat after 4
TYPING_SETTLE = 3.0
TYPING_LIMIT = 20.0  # typing itself takes 5 seconds
# Rest after using a chat. Long enough to see memory that the app frees once it has been idle.
CHAT_REST = 8.0
ROUND_FRAMES = 20  # wheel events of one round of scrolling, one per frame
LONG_CHAT_ROUNDS = 30  # with six notches per frame they go over 90 messages of `long-chats`
STREAM_SECONDS = 6.0
IDLE_SECONDS = 5.0
SWITCH_ROUNDS = 5
KEY_MS = 40  # 25 keys per second
TYPED = ("the quick brown fox jumps over the lazy dog " * 3)[:120]
CHATS, MESSAGES = 3, 300
CODE_LINES, TABLE_ROWS = 60, 12  # of a long answer
BIG_FILE_BYTES = 10_000_000
PROJECT_FILE = "crates/creso-core/src/config.rs"

# A message that is sent as soon as its chat is loaded.
QUEUE = {"prompts": [{"id": 1, "text": "Go on", "attachments": []}], "resume": True}

CONFIG = """schema_version = 1
onboarding_completed = true
auto_check_updates = false
auto_update_agent_clis = false
auto_check_extension_updates = false
suggest_language_packs = false
autosave = true
autosave_timing = "immediate"
sidebar_position = "right"
agent_dock_visible = {dock}
agent_dock_width = 320.0
"""

# Where the generated chats appear in the 320 px wide dock on the left (see `measure_chats`).
CHAT_ARCHIVE_BUTTONS = ((175, 157), (175, 191), (175, 225))  # by the number of older chats
FILE_START = (398, 71)  # the first letter of the open file, right of the dock
CHAT_ROWS_X = 90  # the same rows, left of their buttons
CHAT_ROWS = (0, 142, 190, 98)  # x, y, width, height
CHAT_TIMELINE = (0, 330, 310, 480)  # without the blinking message box


@dataclass(frozen=True)
class Metric:
    key: str
    title: str
    digits: int


def memory_metrics(prefix: str = "", when: str = "") -> tuple[Metric, ...]:
    return (
        Metric(f"{prefix}pss", f"Memory{when} (PSS), MiB", 1),
        Metric(f"{prefix}anon", f"Anonymous memory{when}, MiB", 1),
        Metric(f"{prefix}graphics", f"Graphics buffers{when}, MiB", 1),
    )


STARTUP = (Metric("startup", "Start to first window, ms", 0), *memory_metrics(),
           Metric("editor_pss", "Memory of the editor alone (PSS), MiB", 1),
           Metric("idle_cpu", "CPU time per second without any input, ms", 2))
TYPING = (Metric("cpu_per_key", "CPU time per typed key, ms", 2),)
CHAT = (*memory_metrics("open_", ", chats open"),
        *memory_metrics("scrolled_", ", scrolled through"),
        *memory_metrics("archived_", ", chat archived"))
LONG_CHAT = (*memory_metrics("open_", ", chats open"),
             *memory_metrics("scrolled_", ", scrolled over 90 messages"),
             *memory_metrics("further_", ", scrolled over 180 messages"),
             *memory_metrics("archived_", ", all chats archived"),
             Metric("up_cpu", "CPU time per frame, scrolling up, ms", 2),
             Metric("down_cpu", "CPU time per frame, scrolling back down, ms", 2))
STREAM_TYPING = (Metric("stream_cpu", "CPU time per second of answer, ms", 1),
                 Metric("cpu_per_key", "CPU time per typed key meanwhile, ms", 2))
STREAMS = (Metric("stream_cpu", "CPU time per second of answers, ms", 1),)
SWITCH = (*memory_metrics("open_", ", chats open"),
          Metric("switch_first", "End of a click on a chat to its first frame, ms", 1),
          Metric("switch_last", "End of a click on a chat to its last frame, ms", 1),
          Metric("switch_cpu", "CPU time per opened chat, ms", 1),
          *memory_metrics("visited_", ", all chats visited"))


@dataclass(frozen=True)
class Scenario:
    name: str
    title: str
    metrics: tuple[Metric, ...]
    file: str | None = None  # below the folder with the test files


SCENARIOS = (
    Scenario("no-project", "No project", STARTUP),
    Scenario("repository", "This repository", STARTUP, "project/README.md"),
    Scenario("big-file", "10 MB Rust file", STARTUP, "big/big.rs"),
    Scenario("type-rust", "Typing, small Rust file", TYPING, "small/code.rs"),
    Scenario("type-text", "Typing, text file", TYPING, "small/plain.txt"),
    Scenario("type-repository", "Typing, file of this repository", TYPING, f"project/{PROJECT_FILE}"),
    Scenario("chats", f"{CHATS} chats with {MESSAGES} messages each", CHAT, "small/plain.txt"),
    Scenario("long-chats", f"{CHATS} chats with {MESSAGES} messages each, long answers", LONG_CHAT,
             "small/plain.txt"),
    Scenario("switch-chats", f"This repository, {CHATS} long chats", SWITCH, "project/README.md"),
    Scenario("stream-type", "Typing, text file, while a chat streams", STREAM_TYPING,
             "small/plain.txt"),
    Scenario("stream-chats", f"{CHATS} chats stream", STREAMS, "small/plain.txt"),
)


# --- calculations --------------------------------------------------------------------------

def build_order(run: int) -> tuple[str, str]:
    """Alternates, and swaps who goes first each run, so a slow drift hits both builds alike."""
    return BUILDS if run % 2 == 0 else BUILDS[::-1]


def cpu_per_key(typing_ns: int, seconds: float, idle_ns: int, idle_seconds: float, keys: int) -> float:
    """Milliseconds of CPU time per key above what the app uses while nobody types."""
    value = (typing_ns - idle_ns / idle_seconds * seconds) / 1e6 / keys
    if value <= 0:
        raise BenchError("typing used no more CPU time than the idle app")
    return value


def summary(samples: list[float | None]) -> dict | None:
    """Median, smallest, and largest value; None when a run failed or there is none."""
    if not samples or any(value is None for value in samples):
        return None
    return {"median": statistics.median(samples), "min": min(samples), "max": max(samples)}


def compare(before: dict | None, after: dict | None, runs: int) -> dict | None:
    """The change of the median, and whether the two ranges stay apart (None: too few runs)."""
    if before is None or after is None:
        return None
    apart = after["min"] > before["max"] or after["max"] < before["min"]
    return {
        "change": after["median"] - before["median"],
        "percent": (after["median"] / before["median"] - 1) * 100,
        "outside_range": apart if runs >= 3 else None,
    }


def cell(samples: list[float | None], digits: int) -> str:
    stats = summary(samples)
    if stats is None:
        failed = sum(value is None for value in samples)
        return f"failed ({failed} of {len(samples)} runs)" if samples else "failed"
    low, high = f"{stats['min']:.{digits}f}", f"{stats['max']:.{digits}f}"
    return f"{stats['median']:.{digits}f} ({low}–{high})"


def change_cell(change: dict | None, digits: int) -> str:
    if change is None:
        return "–"
    value = f"{change['change']:+.{digits}f}"
    if float(value) == 0:
        value = value.lstrip("+-")
    percent = f"{change['percent']:+.1f}"
    if float(percent) == 0:
        percent = percent.lstrip("+-")
    text = f"{value} ({percent} %)".replace("-", "−")
    return f"**{text}**" if change["outside_range"] else text


def table(scenarios: list[Scenario], samples: dict, runs: int) -> str:
    lines = ["| Scenario | Measurement | Before | After | Change |", "| --- | --- | ---: | ---: | ---: |"]
    for scenario in scenarios:
        for index, metric in enumerate(scenario.metrics):
            values = samples[scenario.name][metric.key]
            change = compare(*(summary(values[build]) for build in BUILDS), runs)
            cells = [scenario.title if index == 0 else "", metric.title,
                     *(cell(values[build], metric.digits) for build in BUILDS),
                     change_cell(change, metric.digits)]
            lines.append("| " + " | ".join(cells) + " |")
    return "\n".join(lines) + "\n"


# --- generated files -----------------------------------------------------------------------

def rust_source(size: int) -> str:
    """Numbered functions, at least `size` bytes."""
    parts, length, number = [], 0, 0
    while length < size:
        part = f"fn line_{number}(value: usize) -> usize {{\n    value * {number} + 1\n}}\n\n"
        parts.append(part)
        length += len(part)
        number += 1
    return "".join(parts)


def workspace_hash(folder: str) -> int:
    """64-bit FNV-1a like `workspace_hash` in creso-agents/src/stored_chat.rs."""
    value = 0xCBF29CE484222325
    for byte in folder.encode():
        value = (value ^ byte) * 0x100000001B3 % 2**64
    return value


def chat_message(number: int) -> dict:
    if number % 2 == 0:
        role, text = "User", f"Question {number}: what does step {number} change, and why?"
    else:
        role = "Assistant"
        text = (f"## Answer {number}\n\nStep {number} moves the check into `step_{number}`, so the "
                "caller no longer repeats it. Nothing else depends on the **old order**.\n\n"
                f"```rust\nfn step_{number}(value: usize) -> usize {{\n    value + {number}\n}}\n```\n\n"
                "- the first caller stays as it is\n- the second one uses the new function\n")
    return {"id": number + 1, "role": role, "text": text, "thinking": "", "tool_calls": [],
            "context_chips": [], "is_streaming": False}


def long_chat_message(number: int) -> dict:
    """Like `chat_message`, but an answer has a long code block and a table."""
    message = chat_message(number)
    if number % 2:
        code = "".join(f"    let value_{number}_{line} = compute(value, {line} * {number}); // step {line} of {number}\n"
                       for line in range(CODE_LINES))
        rows = "".join(f"| `src/file_{number}_{row}.rs` | {row * number} | {row + number} |\n"
                       for row in range(TABLE_ROWS))
        message["text"] += (f"\n```rust\nfn long_step_{number}(value: usize) -> usize {{\n{code}}}\n```\n\n"
                            f"| File | Before | After |\n|---|---:|---:|\n{rows}")
    return message


def chat_store(folder: Path, message=chat_message, streaming: int = 0) -> dict:
    """The saved chats of a project (`WorkspaceChatStore`). The last one opens. The newest
    `streaming` chats go on with a waiting prompt (`QUEUE`)."""
    usage = {"input_tokens": 0, "output_tokens": 0, "cached_input_tokens": 0,
             "context_window_tokens": None, "plan_label": None, "quota_windows": []}
    chats = [{
        "id": f"bench-{index}", "provider": "codex", "profile_id": None, "profile_label": "Default",
        "account_label": None, "remote_session_id": None, "title": f"Chat {index}",
        "cwd": str(folder), "messages": [message(number) for number in range(MESSAGES)],
        "usage": usage, "archived": False, "updated_at_secs": 1000 + index,
        "opened_at_ms": 1000 + index,
    } for index in range(CHATS)]
    for chat in chats[CHATS - streaming:]:
        chat.update(provider="cursor", queue=QUEUE)
    return {"schema_version": 1, "chats": chats, "last_chat_number": CHATS}


def write_files(folder: Path, wanted: list[Scenario]) -> None:
    files = {scenario.file for scenario in wanted if scenario.file}
    (folder / "small").mkdir(parents=True)
    (folder / "small" / "code.rs").write_text(rust_source(30_000))
    (folder / "small" / "plain.txt").write_text("hello world\n" * 1000)
    if "big/big.rs" in files:
        (folder / "big").mkdir()
        (folder / "big" / "big.rs").write_text(rust_source(BIG_FILE_BYTES))
    if any(name.startswith("project/") for name in files):
        subprocess.run(["git", "clone", "--quiet", "--depth", "1", f"file://{ROOT}",
                        str(folder / "project")], check=True)


# --- measurements --------------------------------------------------------------------------

def read_memory(session, app, prefix: str, got: dict) -> None:
    memory = session.memory(app)
    got.update({f"{prefix}{key}": value for key, value in memory.items() if key != "drivers"})
    if "graphics" not in memory:
        raise BenchError("the graphics driver reports no buffers in /proc/<pid>/fdinfo")
    got["drivers"] = memory["drivers"]


def measure_startup(session, app, got: dict, _file: Path | None) -> None:
    time.sleep(SETTLE)
    read_memory(session, app, "", got)
    editor = Path(f"/proc/{app.process.pid}/smaps_rollup").read_text()
    got["editor_pss"] = desk.parse_memory(editor)[0] / 1024
    used, seconds = watch_cpu(programs(session, app), IDLE_SECONDS)
    got["idle_cpu"] = used / 1e6 / seconds


def watch_cpu(pids: list[int], seconds: float) -> tuple[int, float]:
    """The CPU time of these processes in ns, and how long they were watched."""
    meter, start = desk.CpuMeter(desk.thread_cpu(pids)), time.monotonic()
    while time.monotonic() - start < seconds:
        time.sleep(0.1)
        meter.add(desk.thread_cpu(pids))
    return meter.used, time.monotonic() - start


def measure_typing(session, app, got: dict, file: Path) -> None:
    time.sleep(TYPING_SETTLE)
    type_text(session, app, got, file, session.pids(app), 2.0)


def type_text(session, app, got: dict, file: Path, pids: list[int], idle_seconds: float) -> None:
    """Types into `file`. What the processes used before that is not the keys' work."""
    original = file.read_bytes()
    try:
        idle, idle_seconds = watch_cpu(pids, idle_seconds)

        # The app needs a moment to notice wtype's keyboard; without the pause it misses the first
        # keys. Counting starts after the keyboard appeared and before the first key.
        typing = subprocess.Popen(["wtype", "-s", "600", "-d", str(KEY_MS), TYPED], env=session.env,
                                  stdin=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            time.sleep(0.3)
            meter, start = desk.CpuMeter(desk.thread_cpu(pids)), time.monotonic()
            # Counts until the whole text is in the file, so an app that falls behind the keys pays
            # for all of its work, and half a second longer for what follows the last key.
            arrived = None
            while arrived is None or time.monotonic() - arrived < 0.5:
                time.sleep(0.1)
                meter.add(desk.thread_cpu(pids))
                if arrived is None and typed_arrived(file, original):
                    arrived = time.monotonic()
                elif arrived is None and time.monotonic() - start > TYPING_LIMIT:
                    raise BenchError(
                        f"the typed text did not arrive in {file.name}: it starts with "
                        f"{file.read_bytes()[:len(TYPED) + 20].decode(errors='replace')!r}")
            seconds = time.monotonic() - start
        finally:
            if typing.poll() is None:
                typing.kill()
                typing.wait()
        if not typed_arrived(file, original):
            raise BenchError(f"{file.name} changed again after the typed text had arrived")
        got["cpu_per_key"] = cpu_per_key(meter.used, seconds, idle, idle_seconds, len(TYPED))
        got["stream_cpu"] = idle / 1e6 / idle_seconds
    finally:
        file.write_bytes(original)


def typed_arrived(file: Path, original: bytes) -> bool:
    """The caret starts at the top, so the file must be the typed text and then its old content."""
    return file.read_bytes() == TYPED.encode() + original


def flick(session, notches: int) -> None:
    """One round of quick scrolling: so many notches of the wheel per frame, up when negative."""
    for _ in range(ROUND_FRAMES):
        for _ in range(abs(notches)):
            session.pointer.scroll(1 if notches > 0 else -1)
        time.sleep(1 / 60)
    time.sleep(0.2)


def point_at_chat(session) -> None:
    x, y, width, height = CHAT_TIMELINE
    session.pointer.move(x + width // 2, y + height // 2)
    time.sleep(0.5)


def scroll_to_top(session, max_rounds: int = 200) -> None:
    """Turns the mouse wheel over the chat until its picture no longer changes."""
    point_at_chat(session)
    last, moved, still = session.screenshot(CHAT_TIMELINE), 0, 0
    for _ in range(max_rounds):
        flick(session, -3)
        picture = session.screenshot(CHAT_TIMELINE)
        still = still + 1 if picture == last else 0
        moved += picture != last
        last = picture
        if still == 3:
            break
    else:
        raise BenchError("scrolling did not reach the start of the chat")
    # Far more than a screen: a few changed pictures would be a hover effect, not a scroll.
    if moved < 10:
        raise BenchError("the chat did not scroll")


def archived_ids(app) -> list[str]:
    """Archived chats in the store of the build, which 4.6 and earlier kept in `agent-chats`."""
    ids = []
    data = app.base / "data" / "cresoedit"
    for index in (data / "agent-chats").glob("*.archive-index.json"):
        ids += [chat["id"] for chat in json.loads(index.read_text())["chats"]]
    for file in (data / "chats" / "projects").glob("*/*.json"):
        if file.name == "project.json":
            continue
        with file.open() as text:
            chat = json.loads(text.readline()).get("chat", {})
        if chat.get("archived"):
            ids.append(chat["id"])
    return ids


def programs(session, app) -> list[int]:
    """The editor and the chat manager it started, without the agents."""
    pids = [app.process.pid]
    for pid in session.pids(app):
        try:
            arguments = Path(f"/proc/{pid}/cmdline").read_bytes().split(b"\0")
        except OSError:
            continue
        if b"--chat-manager" in arguments:
            pids.append(pid)
    return pids


def measure_chats(session, app, got: dict, _file: Path, use=None) -> None:
    try:
        (use or use_chats)(session, app, got)
    except BaseException:
        # Only the later steps prove that the chats were on screen, so no value stands alone.
        got.clear()
        raise


def archive_open_chat(session, app, index: int) -> None:
    """Archives the chat `index`, which is the open one: the newest of those left."""
    before = archived_ids(app)
    session.pointer.move(*CHAT_ARCHIVE_BUTTONS[index])
    time.sleep(0.5)
    session.pointer.click()
    deadline = time.monotonic() + 5
    while len(ids := archived_ids(app)) == len(before):
        if time.monotonic() > deadline:
            raise BenchError("the click on the archive button did not archive the chat; if the "
                             "dock looks different now, adjust CHAT_ARCHIVE_BUTTONS")
        time.sleep(0.05)
    if set(ids) - set(before) != {f"bench-{index}"}:
        raise BenchError(f"the click archived {ids}, not the open chat bench-{index}")


def use_chats(session, app, got: dict) -> None:
    time.sleep(SETTLE)
    read_memory(session, app, "open_", got)
    scroll_to_top(session)
    time.sleep(CHAT_REST)
    read_memory(session, app, "scrolled_", got)
    archive_open_chat(session, app, CHATS - 1)
    time.sleep(CHAT_REST)
    read_memory(session, app, "archived_", got)


def measure_long_chats(session, app, got: dict, file: Path) -> None:
    measure_chats(session, app, got, file, use_long_chats)


def scroll_long_chat(session, app, notches: int) -> float:
    """Scrolls over 90 messages. Returns the milliseconds of CPU time per frame."""
    pids = session.pids(app)
    before = session.screenshot(CHAT_TIMELINE)
    meter = desk.CpuMeter(desk.thread_cpu(pids))
    for _ in range(LONG_CHAT_ROUNDS):
        flick(session, notches)
        meter.add(desk.thread_cpu(pids))
    if session.screenshot(CHAT_TIMELINE) == before:
        raise BenchError("the chat did not scroll")
    return meter.used / 1e6 / (LONG_CHAT_ROUNDS * ROUND_FRAMES)


def use_long_chats(session, app, got: dict) -> None:
    time.sleep(SETTLE)
    read_memory(session, app, "open_", got)
    point_at_chat(session)
    up = []
    for prefix in ("scrolled_", "further_"):
        up.append(scroll_long_chat(session, app, -6))
        time.sleep(CHAT_REST)
        read_memory(session, app, prefix, got)
    got["up_cpu"] = statistics.mean(up)
    got["down_cpu"] = scroll_long_chat(session, app, 6)
    for index in reversed(range(CHATS)):
        archive_open_chat(session, app, index)
    time.sleep(CHAT_REST)
    read_memory(session, app, "archived_", got)


def use_all_chats(session, app, got: dict) -> None:
    """Opens the chats in turn. The first round is not counted: its chats are new."""
    time.sleep(SETTLE)
    read_memory(session, app, "open_", got)
    log_file = app.base / "app.log"
    order = [index % CHATS for index in range(SWITCH_ROUNDS * CHATS)]
    meter = first = None
    pids = programs(session, app)
    for number, index in enumerate(order):
        if number == CHATS:
            first = log_file.stat().st_size
            meter = desk.CpuMeter(desk.thread_cpu(pids))
        session.pointer.move(CHAT_ROWS_X, CHAT_ARCHIVE_BUTTONS[index][1])
        time.sleep(0.3)
        before = session.screenshot(CHAT_ROWS)
        session.pointer.click()
        time.sleep(0.7)
        if meter:
            meter.add(desk.thread_cpu(pids))
        if session.screenshot(CHAT_ROWS) == before:
            raise BenchError(f"the click did not open the chat bench-{index}; if the dock looks "
                             "different now, adjust CHAT_ROWS")
    with log_file.open() as trace:
        trace.seek(first)
        clicks = desk.frame_times(trace.read())
    counted = len(order) - CHATS
    if len(clicks) != counted or not all(clicks):
        raise BenchError(f"the trace shows {len(clicks)} of {counted} clicks, or one without a frame")
    got["switch_first"] = statistics.median(frames[0] for frames in clicks)
    got["switch_last"] = statistics.median(frames[-1] for frames in clicks)
    got["switch_cpu"] = meter.used / 1e6 / counted
    time.sleep(CHAT_REST)
    read_memory(session, app, "visited_", got)


def measure_switches(session, app, got: dict, file: Path) -> None:
    measure_chats(session, app, got, file, use_all_chats)


def install_agent(base: Path) -> None:
    """Makes the agent of bench-app-agent.py the program of the provider `cursor`."""
    agent = base / "agent" / "agent"
    agent.parent.mkdir()
    source = Path(__file__).with_name("bench-app-agent.py").read_text()
    agent.write_text(f"#!{sys.executable} -I\n" + source.split("\n", 1)[1])
    agent.chmod(0o755)
    (base / "config" / "cresoedit" / "agents.json").write_text(json.dumps(
        {"schema_version": 1, "custom_binaries": {"cursor": str(agent)}}))


def queue_in_chat_files(data: Path, streaming: int) -> bool:
    """Lets the newest `streaming` chats in the store of builds after 4.6 go on with a waiting
    prompt. Returns `False` for a build that has no such store."""
    files = [file for file in (data / "chats" / "projects").glob("*/*.json")
             if '"messages":[' in file.read_text()]
    chats = [(file, *map(json.loads, file.read_text().split("\n")[:2])) for file in files]
    chats.sort(key=lambda chat: chat[1]["chat"]["opened_at_ms"])
    for file, header, body in chats[len(chats) - streaming:]:
        header["queued"] = len(QUEUE["prompts"])
        file.write_text(json.dumps(header) + "\n" + json.dumps(body | {"queue": QUEUE}))
    return bool(chats)


def let_chats_wait(session, exe: Path, app_base: Path, targets: list[Path], old: Path, store: dict,
                   streaming: int) -> None:
    """Gives the newest chats a waiting prompt in the store the build reads. Builds after 4.6 take
    the chats over from the `old` one first, and would not send a prompt that comes from there."""
    app = session.launch(exe, app_base, targets)
    try:
        session.wait_for_window(app)
        time.sleep(SETTLE)
    finally:
        session.stop_app(app)
    shutil.rmtree(app_base / "rt")
    if not queue_in_chat_files(desk.app_folder(app_base / "data"), streaming):
        old.write_text(json.dumps(store))


def stream(app, agents: int) -> None:
    """Lets the agents answer, once all of them are connected and have their prompt."""
    time.sleep(SETTLE)
    (app.base / "agent" / "stream").touch()
    time.sleep(1)
    if (running := connected_agents(app)) != agents:
        raise BenchError(f"{running} of {agents} agents run: {app.log_tail()}")


def connected_agents(app) -> int:
    program = str(app.base / "agent" / "agent").encode()
    count = 0
    for path in Path("/proc").glob("[0-9]*/cmdline"):
        try:
            arguments = path.read_bytes().split(b"\0")
        except OSError:
            continue
        count += program in arguments and b"acp" in arguments
    return count


def measure_stream_typing(session, app, got: dict, file: Path) -> None:
    before = session.screenshot(CHAT_TIMELINE)
    stream(app, 1)
    if session.screenshot(CHAT_TIMELINE) == before:
        raise BenchError("the answer does not show in the chat")
    session.pointer.move(*FILE_START)  # the open chat has the keyboard
    time.sleep(0.2)
    session.pointer.click()
    type_text(session, app, got, file, programs(session, app), STREAM_SECONDS)


def measure_streams(session, app, got: dict, _file: Path) -> None:
    stream(app, CHATS)
    used, seconds = watch_cpu(programs(session, app), STREAM_SECONDS)
    got["stream_cpu"] = used / 1e6 / seconds


def measure(session, scenario: Scenario, exe: Path, files: Path) -> tuple[dict, str | None]:
    """One launch: the values it got and what went wrong."""
    base = session.root / "app"
    session.make_profile(base)
    streaming = {STREAM_TYPING: 1, STREAMS: CHATS}.get(scenario.metrics, 0)
    chats = scenario.metrics in (CHAT, LONG_CHAT, SWITCH) or streaming > 0
    (base / "config" / "cresoedit").mkdir()
    (base / "config" / "cresoedit" / "config.toml").write_text(
        CONFIG.format(dock="true" if chats else "false"))
    file = files / scenario.file if scenario.file else None
    if chats:
        store = desk.app_folder(base / "data") / "agent-chats"
        store.mkdir(parents=True)
        message = long_chat_message if scenario.metrics in (LONG_CHAT, SWITCH) else chat_message
        name = f"{workspace_hash(str(file.parent)):016x}.json"
        saved = chat_store(file.parent, message, streaming)
        without_queue = {**saved, "chats": [{key: value for key, value in chat.items() if key != "queue"}
                                            for chat in saved["chats"]]}
        (store / name).write_text(json.dumps(without_queue))
        if streaming:
            install_agent(base)
    project = files / "project" if file and scenario.file.startswith("project/") else None
    targets = [project or file.parent, file] if file else []
    session.pointer.move(desk.WIDTH - 1, desk.HEIGHT - 1)
    got: dict = {}
    if streaming:
        try:
            let_chats_wait(session, exe, base, targets, store / name, saved, streaming)
        except (BenchError, OSError) as error:
            shutil.rmtree(base, ignore_errors=True)
            return got, str(error)
    app = session.launch(exe, base, targets, trace=scenario.metrics is SWITCH)
    try:
        startup = session.wait_for_window(app)
        if scenario.metrics is STARTUP:
            got["startup"] = startup
        session.check_accessibility(app)
        kind = {STARTUP: measure_startup, TYPING: measure_typing, CHAT: measure_chats,
                LONG_CHAT: measure_long_chats, SWITCH: measure_switches,
                STREAM_TYPING: measure_stream_typing, STREAMS: measure_streams}
        kind[scenario.metrics](session, app, got, file)
        got.setdefault("drivers", session.memory(app).get("drivers", []))
    except (BenchError, OSError) as error:
        return got, str(error)
    finally:
        session.stop_app(app)
        shutil.rmtree(base, ignore_errors=True)
    return got, None


# --- the run -------------------------------------------------------------------------------

def log(text: str) -> None:
    sys.stderr.write(text + "\n")
    sys.stderr.flush()


def describe_build(path: Path) -> dict:
    with path.open("rb") as handle:
        digest = hashlib.file_digest(handle, "sha256").hexdigest()
    return {"path": str(path), "sha256": digest, "bytes": path.stat().st_size}


def executable(value: str) -> Path:
    path = Path(value).expanduser().resolve()
    if not path.is_file() or not os.access(path, os.X_OK):
        raise argparse.ArgumentTypeError(f"{value} is not a program")
    return path


def positive(value: str) -> int:
    number = int(value)
    if number < 1:
        raise argparse.ArgumentTypeError("must be at least 1")
    return number


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("before", type=executable, metavar="BEFORE", help="the first program")
    parser.add_argument("after", type=executable, metavar="AFTER", help="the program to compare")
    parser.add_argument("--scenario", action="append", choices=[s.name for s in SCENARIOS],
                        help="measure only this scenario (repeatable; default: all)")
    parser.add_argument("--runs", type=positive, default=5, help="launches per build and scenario (default 5)")
    parser.add_argument("--accessibility", choices=("off", "on"), default="off",
                        help="tell the app that a screen reader is active (default off)")
    parser.add_argument("--json", type=Path, metavar="FILE", help="also write every value to FILE")
    args = parser.parse_args(argv)
    if args.json and (args.json.is_dir() or not os.access(args.json.absolute().parent, os.W_OK)):
        parser.error(f"cannot write {args.json}")
    return args


def report(args, scenarios: list[Scenario], results: dict) -> str:
    builds = results["builds"]
    lines = [f"# CresoEdit, two builds compared ({results['date']})", ""]
    for name in BUILDS:
        build = builds[name]
        lines.append(f"- {name.title()}: `{build['path']}` ({build['bytes'] / 2**20:.1f} MiB, "
                     f"sha256 {build['sha256'][:12]})")
    if builds["before"]["sha256"] == builds["after"]["sha256"]:
        lines.append("- Both are the same program: every change below is measurement noise.")
    lines += [
        f"- Machine: {results['machine']}; graphics: {', '.join(results['drivers']) or 'unknown'}; "
        f"load average {results['load'][0]:.1f} at the start, {results['load'][1]:.1f} at the end",
        f"- Accessibility (as if a screen reader were running): {args.accessibility}",
        f"- {args.runs} runs per build, alternating; this repository at {results['commit']}",
        "", table(scenarios, results["samples"], args.runs),
        "Median (smallest–largest value). "
        + ("**Bold** changes lie outside the range: the values of the two builds do not overlap. "
           "All others may be noise." if args.runs >= 3
           else "Too few runs to tell a change from noise; use at least 3."),
    ]
    if results["errors"]:
        lines += ["", "Failed measurements:", ""]
        lines += [f"- {e['scenario']}, {e['build']}, run {e['run']}: {e['error']}" for e in results["errors"]]
    return "\n".join(lines) + "\n"


def bench(args, scenarios: list[Scenario]) -> dict:
    exes = {"before": args.before, "after": args.after}
    running = {path for _, path, _ in proc.process_table().values()}
    for exe in exes.values():
        if str(exe) in running:
            raise BenchError(f"{exe} is running; it would share its memory with the measured one. "
                             "Quit it or measure a copy of the program")
    commit = subprocess.run(["git", "-C", str(ROOT), "rev-parse", "--short", "HEAD"],
                            capture_output=True, text=True, check=True).stdout.strip()
    results = {
        "date": time.strftime("%Y-%m-%d %H:%M"),
        "machine": proc.machine_label().removesuffix(", Hyprland"),
        "commit": commit,
        "accessibility": args.accessibility,
        "runs": args.runs,
        "builds": {name: describe_build(exe) for name, exe in exes.items()},
        "samples": {s.name: {m.key: {b: [] for b in BUILDS} for m in s.metrics} for s in scenarios},
        "errors": [],
    }
    drivers: set[str] = set()
    load = [os.getloadavg()[0]]
    with desk.Session(proc, args.accessibility == "on") as session:
        files = session.root / "files"
        write_files(files, scenarios)
        for name in BUILDS:
            log(f"Warm-up, {name} (not counted)")
            _, error = measure(session, SCENARIOS[0], exes[name], files)
            if error:
                log(f"  ! {error}")
        for scenario in scenarios:
            for run in range(args.runs):
                for build in build_order(run):
                    got, error = measure(session, scenario, exes[build], files)
                    drivers.update(got.get("drivers", ()))
                    for metric in scenario.metrics:
                        results["samples"][scenario.name][metric.key][build].append(got.get(metric.key))
                    log(f"{scenario.name} {run + 1}/{args.runs} {build}: " + ", ".join(
                        f"{m.key} {got[m.key]:.{m.digits}f}" for m in scenario.metrics if m.key in got))
                    if error:
                        log(f"  ! failed: {error}")
                        results["errors"].append({"scenario": scenario.name, "build": build,
                                                  "run": run + 1, "error": error})
    for name, exe in exes.items():
        if describe_build(exe) != results["builds"][name]:
            raise BenchError(f"{exe} changed during the run; measure a copy of it")
    results["drivers"] = sorted(drivers)
    results["load"] = [*load, os.getloadavg()[0]]
    return results


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    if not sys.platform.startswith("linux"):
        log("ERROR: this benchmark runs on Linux only.")
        return 1
    missing = [tool for tool in desk.TOOLS if shutil.which(tool) is None]
    if missing:
        log("ERROR: not installed: " + ", ".join(missing))
        return 1
    scenarios = [s for s in SCENARIOS if not args.scenario or s.name in args.scenario]

    def interrupt(*_):
        raise KeyboardInterrupt

    # All of these run the same cleanup. SIGINT too: a shell that starts the script in the
    # background turns Ctrl+C off for it.
    for number in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, interrupt)
    try:
        results = bench(args, scenarios)
    except KeyboardInterrupt:
        log("Stopped; everything was cleaned up.")
        return 130
    except (BenchError, OSError, subprocess.CalledProcessError) as error:
        log(f"ERROR: {error}")
        return 1
    sys.stdout.write(report(args, scenarios, results))
    if args.json:
        args.json.write_text(json.dumps(results, indent=2) + "\n")
    return int(bool(results["errors"]))


if __name__ == "__main__":
    sys.exit(main())
