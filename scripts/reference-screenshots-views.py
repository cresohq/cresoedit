"""The views reference-screenshots.py takes, and the files they show.

Loaded by reference-screenshots.py; do not run directly. The app sees everything below `DEMO`.
Dates are fixed, so ages ("6 years ago") change once a year, at the end of June.
"""

from __future__ import annotations

import hashlib
import json
import os
import subprocess
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

DEMO = Path("/tmp/demo")  # inside the sandbox, the same for every run
HOME = DEMO / "home"
PROJECT = HOME / "harbor"
DAY = "2020-07-0{}T10:00:00+0000"
SECS = 1_593_597_600  # 2020-07-01 10:00 UTC


# --- steps ---------------------------------------------------------------------------------

@dataclass(frozen=True)
class Keys:
    """Arguments for wtype."""
    args: tuple[str, ...]


@dataclass(frozen=True)
class Mouse:
    x: int
    y: int
    button: str = ""  # "left", "right", or only move there


def pause(ms: int) -> Keys:
    return Keys(("-s", str(ms)))


def press(chord: str) -> Keys:
    """`press("ctrl+shift+p")`; the last part is a key name of xkbcommon."""
    *modifiers, key = chord.split("+")
    names = {"ctrl": "ctrl", "shift": "shift", "alt": "alt"}
    down = [part for name in modifiers for part in ("-M", names[name])]
    up = [part for name in reversed(modifiers) for part in ("-m", names[name])]
    return Keys((*down, "-k", key, *up, "-s", "120"))


def write(text: str) -> Keys:
    return Keys(("-d", "8", text, "-s", "250"))


@dataclass(frozen=True)
class Wheel:
    """Turns the wheel down by this many notches where the pointer is."""
    notches: int


def click(x: int, y: int) -> Mouse:
    return Mouse(x, y, "left")


def right_click(x: int, y: int) -> Mouse:
    return Mouse(x, y, "right")


def command(name: str) -> list[Keys]:
    """Runs a command of Quick Open."""
    return [press("ctrl+p"), pause(300), write(f">{name}"), pause(200), press("Return"), pause(300)]


# --- views ---------------------------------------------------------------------------------

@dataclass(frozen=True)
class View:
    name: str
    steps: tuple = ()
    open: tuple[str, ...] = ("src/main.rs",)
    project: bool = True
    config: str = ""
    prepare: Callable[[Path], None] | None = None  # gets the demo folder before the launch
    # Parts that change by themselves: (what, x, y, width, height). `compare` leaves them out.
    changing: tuple[tuple[str, int, int, int, int], ...] = ()


def view(name: str, *steps, **options) -> View:
    flat = []
    for step in steps:
        flat += step if isinstance(step, list) else [step]
    return View(name, tuple(flat), **options)


# --- files ---------------------------------------------------------------------------------

MAIN = '''//! Berths and ships of a small harbor.

use std::collections::BTreeMap;

/// A ship that waits for a berth.
#[derive(Debug, Clone, PartialEq)]
pub struct Ship {
    pub name: String,
    pub length: f32,
    pub cargo: Vec<Cargo>,
}

/// What a ship carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cargo {
    Grain,
    Timber,
    Containers(u32),
}

const WARNING: &str = "#e08a4b";

/// All berths, sorted by number.
#[derive(Default)]
pub struct Harbor {
    berths: BTreeMap<u32, Option<Ship>>,
}

impl Harbor {
    /// Gives the ship the first free berth that is long enough.
    pub fn dock(&mut self, ship: Ship) -> Result<u32, String> {
        for (number, berth) in &mut self.berths {
            if berth.is_none() && ship.length < 120.0 {
                if ship.cargo.is_empty() {
                    return Err(format!("{} carries nothing", ship.name));
                }
                *berth = Some(ship);
                return Ok(*number);
            }
        }
        // TODO: let the ship wait at anchor
        Err(String::from("no free berth"))
    }

    pub fn free(&self) -> usize {
        self.berths.values().filter(|berth| berth.is_none()).count()
    }
}

fn main() {
    let mut harbor = Harbor::default();
    harbor.berths.insert(1, None);
    let ship = Ship { name: "Aurora".into(), length: 92.5, cargo: vec![Cargo::Containers(48)] };
    match harbor.dock(ship) {
        Ok(berth) => println!("Aurora lies at berth {berth}"),
        Err(reason) => eprintln!("{WARNING}: {reason}"),
    }
}
'''

README = '''# Harbor

Plans which **ship** gets which *berth*. See the [handbook](https://example.com/handbook).

## Use

1. Add berths.
2. Call `Harbor::dock`.
   - Long ships wait.
   - Empty ships are sent away.

- [x] Berths
- [ ] Anchorage

> Tides are not part of the plan.

| Berth | Length | Ship |
|---|---:|---|
| 1 | 120 m | Aurora |
| 2 | 80 m | *free* |

```rust
let berth = harbor.dock(ship)?;
```

---

![Logo](logo.svg)
'''

SCRIPTS = '''Right to left and mixed text

السفينة أورورا في الرصيف رقم 1
הספינה Aurora עוגנת ברציף 2
Aurora: السفينة ترسو at berth 1 (שלום)

中文：港口计划　日本語：港の計画　한국어: 항구 계획
Ελληνικά, Русский, Türkçe, Tiếng Việt, ไทย
Emoji: ⚓ 🚢 👩‍✈️ 🇩🇪 👍🏽 e\u0301 = é
Ligatures: -> => != <= >= :: |> ..=
Tabs:\tone\ttwo\tthree   and trailing spaces   
A very long line: ''' + "the tide comes in and the tide goes out, " * 12 + "\n"

LOGO = '''<svg xmlns="http://www.w3.org/2000/svg" width="240" height="160" viewBox="0 0 240 160">
  <rect width="240" height="160" rx="16" fill="#1d3557"/>
  <circle cx="120" cy="44" r="14" fill="none" stroke="#f1faee" stroke-width="8"/>
  <path d="M120 58v70M80 96c0 24 20 34 40 34s40-10 40-34M96 76h48" fill="none" stroke="#f1faee"
        stroke-width="8" stroke-linecap="round"/>
</svg>
'''

FILES = {
    "src/main.rs": MAIN,
    "src/tides.rs": "/// Hours between two high tides.\npub const TIDE: f32 = 12.4;\n\npub fn next(hour: f32) -> f32 {\n"
                    "    (hour + TIDE) % 24.0\n}\n",
    "src/notes/scripts.txt": SCRIPTS,
    "README.md": README,
    "Cargo.toml": '[package]\nname = "harbor"\nversion = "0.1.0"\nedition = "2024"\n\n[dependencies]\n',
    "berths.csv": "Berth,Length,Ship\n1,120,Aurora\n2,80,\n3,95,Meridian\n",
    "logo.svg": LOGO,
    ".gitignore": "/target\n",
    ".cresoedit/tasks.toml": '[[task]]\nname = "Test"\ncommand = "cargo test"\n\n[[task]]\nname = "Run"\n'
                             'command = "cargo run"\n\n[task.env]\nRUST_LOG = "debug"\n',
}


def git(folder: Path, *args: str, day: int = 1) -> None:
    date = DAY.format(day)
    env = {
        "PATH": os.environ["PATH"], "HOME": str(folder), "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_AUTHOR_NAME": "Ada", "GIT_AUTHOR_EMAIL": "ada@example.com", "GIT_AUTHOR_DATE": date,
        "GIT_COMMITTER_NAME": "Ada", "GIT_COMMITTER_EMAIL": "ada@example.com", "GIT_COMMITTER_DATE": date,
    }
    subprocess.run(["git", "-C", str(folder), *args], check=True, env=env, stdout=subprocess.DEVNULL,
                   stderr=subprocess.DEVNULL)


def write_project(folder: Path) -> None:
    """A repository with two branches, a remote on GitHub, and changes in every state."""
    folder.mkdir(parents=True)
    git(folder, "init", "--initial-branch=main")
    for key, value in (("user.name", "Ada"), ("user.email", "ada@example.com"), ("gc.auto", "0")):
        git(folder, "config", key, value)
    git(folder, "remote", "add", "origin", "https://github.com/example/harbor.git")
    for name, text in FILES.items():
        path = folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    git(folder, "add", "-A")
    git(folder, "commit", "-m", "Plan the first berths", day=1)
    git(folder, "branch", "tides")
    main = folder / "src/main.rs"
    main.write_text(MAIN.replace("120.0", "110.0"), encoding="utf-8")
    git(folder, "commit", "-am", "Shorten the berths", day=2)
    git(folder, "update-ref", "refs/remotes/origin/main", "HEAD~1")
    git(folder, "config", "branch.main.remote", "origin")
    git(folder, "config", "branch.main.merge", "refs/heads/main")
    # Staged, changed, and new files.
    (folder / "Cargo.toml").write_text(FILES["Cargo.toml"].replace("0.1.0", "0.2.0"), encoding="utf-8")
    git(folder, "add", "Cargo.toml")
    main.write_text(MAIN.replace("        // TODO: let the ship wait at anchor\n",
                                 "        // TODO: let the ship wait at anchor\n        // FIXME: ask the pilot\n")
                    .replace("    pub fn free(&self)", "    /// Berths without a ship.\n    pub fn free(&self)"),
                    encoding="utf-8")
    (folder / "src/anchor.rs").write_text("pub struct Anchor;\n", encoding="utf-8")


def project_hash(folder: Path) -> int:
    """64-bit FNV-1a like `workspace_hash` in creso-agents/src/stored_chat.rs."""
    value = 0xCBF29CE484222325
    for byte in str(folder).encode():
        value = (value ^ byte) * 0x100000001B3 % 2**64
    return value


def pilot_folder(project: Path) -> str:
    """Like `project_folder_name` in creso-core/src/paths.rs."""
    return f"{project.name}-{hashlib.sha256(str(project).encode()).hexdigest()[:12]}"


ANSWER = '''The berth check compares the **ship's length** with a fixed number:

```rust
if berth.is_none() && ship.length < 110.0 {
```

- Berth 2 is only 80 m long, so a 92 m ship would not fit.
- `free` does not look at the length at all.

| Berth | Fits |
|---|---|
| 1 | yes |
| 2 | no |

I would give every berth its own length.
'''


def message(number: int, role: str, text: str, **more) -> dict:
    return {"id": number, "role": role, "text": text, "thinking": "", "tool_calls": [],
            "context_chips": [], "is_streaming": False, "created_at_secs": SECS + number * 60, **more}


def tool(name: str, summary: str, output: str, status: str = "Completed") -> dict:
    return {"call_id": f"{name}-{summary}", "name": name, "summary": summary, "output": output,
            "status": status, "touched_files": []}


def chat(name: str, title: str, messages: list[dict], provider: str = "codex", **more) -> dict:
    usage = {"input_tokens": 12_400, "output_tokens": 1_800, "cached_input_tokens": 0,
             "context_window_tokens": 200_000, "plan_label": None, "quota_windows": []}
    return {"id": name, "provider": provider, "profile_id": None, "profile_label": "Default",
            "account_label": None, "remote_session_id": None, "title": title, "cwd": str(PROJECT),
            "messages": messages, "usage": usage, "archived": False, "updated_at_secs": SECS,
            "opened_at_ms": 1000, **more}


def write_chats(demo: Path) -> None:
    talk = [
        message(1, "User", "Why does **Meridian** get no berth?"),
        message(2, "Assistant", ANSWER, thinking="The length is compared with a constant. Check the callers.",
                tool_calls=[tool("Read", "src/main.rs", "57 lines"),
                            tool("Bash", "cargo test", "running 3 tests\ntest result: FAILED", "Failed")]),
        message(3, "User", "Do that, please."),
    ]
    chats = [
        chat("demo-1", "Harbor tides", [message(1, "User", "When is the next high tide?")], "claude"),
        chat("demo-2", "Berth lengths", talk, opened_at_ms=2000),
    ]
    store = demo / "home/.data/cresoedit/agent-chats"
    store.mkdir(parents=True, exist_ok=True)
    (store / f"{project_hash(PROJECT):016x}.json").write_text(
        json.dumps({"schema_version": 1, "chats": chats, "last_chat_number": 2}))


# --- GitHub --------------------------------------------------------------------------------

def pull_request(number: int, title: str, head: str, **more) -> dict:
    return {"number": number, "title": title, "author": {"login": "ada"}, "headRefName": head,
            "baseRefName": "main", "isDraft": False, "reviewDecision": "",
            "statusCheckRollup": [{"__typename": "CheckRun", "name": "test", "status": "COMPLETED",
                                   "conclusion": "SUCCESS", "detailsUrl": ""}],
            "url": f"https://github.com/example/harbor/pull/{number}", "updatedAt": "2020-07-02T10:00:00Z",
            "state": "OPEN", "isCrossRepository": False, **more}


PULLS = [
    pull_request(12, "Give every berth its own length", "berth-length", reviewDecision="APPROVED"),
    pull_request(11, "Let ships wait at anchor", "anchor", isDraft=True, statusCheckRollup=[
        {"__typename": "CheckRun", "name": "test", "status": "COMPLETED", "conclusion": "FAILURE"}]),
]
PULL = pull_request(
    12, "Give every berth its own length", "berth-length", reviewDecision="APPROVED",
    body="Berths are **not** all the same length.\n\n- add `length` to a berth\n- check it in `dock`",
    mergeable="MERGEABLE",
    reviews=[{"author": {"login": "grace"}, "state": "APPROVED", "body": "Fits.",
              "submittedAt": "2020-07-02T11:00:00Z"}],
    comments=[{"author": {"login": "grace"}, "body": "What about berth 3?", "createdAt": "2020-07-02T10:30:00Z"}],
    files=[{"path": "src/main.rs", "additions": 12, "deletions": 3}])


def run(number: int, title: str, conclusion: str) -> dict:
    return {"databaseId": 100 + number, "number": number, "attempt": 1, "workflowName": "CI",
            "workflowDatabaseId": 7, "displayTitle": title, "headBranch": "main", "headSha": "0123456789abcdef",
            "event": "push", "status": "completed", "conclusion": conclusion,
            "createdAt": "2020-07-02T10:00:00Z", "updatedAt": "2020-07-02T10:05:00Z",
            "url": f"https://github.com/example/harbor/actions/runs/{100 + number}"}


ISSUES = [{"number": number, "title": title, "body": "", "labels": [{"name": "agent:ready"}],
           "createdAt": "2020-07-02T10:00:00Z", "state": "OPEN",
           "url": f"https://github.com/example/harbor/issues/{number}"}
          for number, title in ((7, "Show the tide next to a berth"), (9, "Sort ships by arrival"))]

# The first words of a `gh` call and its answer.
GITHUB = {
    "--version": "gh version 2.80.0 (2025-01-01)",
    "auth status": "github.com\n  ✓ Logged in to github.com account ada (keyring)",
    "pr list": json.dumps(PULLS),
    "pr view": json.dumps(PULL),
    "pr diff": "",
    "run list": json.dumps([run(42, "Shorten the berths", "success"), run(41, "Plan the first berths", "failure")]),
    "workflow list": json.dumps([{"id": 7, "name": "CI", "path": ".github/workflows/ci.yml", "state": "active"}]),
    "issue list": json.dumps(ISSUES),
    "repo view": json.dumps({"nameWithOwner": "example/harbor", "defaultBranchRef": {"name": "main"}}),
    "api": "[]",
}


def write_gh(path: Path) -> None:
    """A `gh` that knows these answers and nothing else."""
    cases = "".join(f"{json.dumps(words)}*) cat <<'ANSWER'\n{answer}\nANSWER\n;;\n"
                    for words, answer in GITHUB.items())
    path.write_text(f"#!/bin/sh\ncase \"$*\" in\n{cases}*) echo \"unknown: $*\" >&2; exit 1;;\nesac\n",
                    encoding="utf-8")
    path.chmod(0o755)


# --- other states of the project -----------------------------------------------------------

def write_conflict(demo: Path) -> None:
    """A merge that stopped at two different lengths."""
    folder = demo / "home/harbor"
    git(folder, "checkout", "--force", "main")
    git(folder, "checkout", "tides")
    (folder / "src/main.rs").write_text(MAIN.replace("120.0", "TIDE_LENGTH"), encoding="utf-8")
    git(folder, "commit", "-am", "Let the tide decide", day=3)
    git(folder, "checkout", "main")
    try:
        git(folder, "merge", "tides")
    except subprocess.CalledProcessError:
        return
    raise RuntimeError("the merge did not conflict")


def write_pilot(demo: Path) -> None:
    write_chats(demo)
    folder = demo / "home/.state/cresoedit/pilot" / pilot_folder(PROJECT)
    folder.mkdir(parents=True)
    provider = {"provider": "codex", "profile_id": None, "model": None, "priority": 0}
    (folder / "settings.json").write_text(json.dumps({"providers": [provider]}))
    # Paused: the next run of an active one would be a clock.
    (folder / "routines.json").write_text(json.dumps({"version": 1, "routines": [{
        "id": "r1", "name": "Morning report", "prompt": "Summarize what changed since yesterday.",
        "schedule": {"every": 1, "unit": "days", "time": {"hour": 8, "minute": 0},
                     "start": {"year": 2020, "month": 7, "day": 1}},
        "provider": provider, "paused": True, "created_at": SECS, "done_until": SECS}]}))


# --- the list ------------------------------------------------------------------------------

SIDEBAR = "sidebar_visible = true\n"
DOCK = "agent_dock_visible = true\n"
EDITOR_OPTIONS = """sticky_scroll = true
bracket_pair_colors = true
show_whitespace = true
soft_wrap = true
"""
STATUS_BAR = "status_bar = {" + ", ".join(f"{item} = true" for item in (
    "cursor_position", "zoom_level", "encoding", "line_ending", "language", "autosave", "soft_wrap",
    "file_display", "theme")) + "}\n"

# The entries of the settings, from top to bottom, and where they are.
SETTINGS = {
    "appearance": 309, "files": 338, "shortcuts": 367, "profiles": 425, "git": 454, "terminal": 483,
    "tasks": 512, "environments": 541, "providers": 599, "agents": 628, "delegation": 657, "pilot": 686,
    "mcp-servers": 715, "skills": 744, "speech": 773, "extensions": 831,
}


def settings(name: str, *steps) -> View:
    return view(f"settings-{name}", press("ctrl+comma"), pause(300), *steps, prepare=write_pilot)


VIEWS = (
    # The window
    view("welcome", open=(), project=False),
    view("onboarding", open=(), project=False, config="onboarding_completed = false\n"),
    view("onboarding-shortcuts", click(1193, 685), open=(), project=False, config="onboarding_completed = false\n"),
    view("menu", click(14, 15)),
    view("status-bar", config=STATUS_BAR),
    view("chinese", press("ctrl+comma"), config='language = "zh-CN"\n' + SIDEBAR),
    # The editor
    view("editor", config=SIDEBAR),
    view("editor-options", press("ctrl+End"), config=EDITOR_OPTIONS),
    view("editor-cursors", click(168, 197), press("ctrl+Left"), press("ctrl+shift+Right"), press("ctrl+d"),
         press("ctrl+d")),
    view("editor-folded", press("ctrl+k"), press("ctrl+0")),
    view("editor-find", press("ctrl+f"), pause(300), write("berth")),
    view("editor-hover", Mouse(228, 260), pause(1200)),
    view("editor-context-menu", right_click(168, 197)),
    view("editor-completion", click(300, 134), write("har")),
    view("editor-split", press("ctrl+backslash"), open=("src/tides.rs", "src/main.rs")),
    view("editor-conflict", prepare=write_conflict),
    view("editor-scripts", open=("src/notes/scripts.txt",)),
    view("edit-with-agent", click(168, 701), press("ctrl+shift+i")),
    view("markdown", open=("README.md",)),
    view("markdown-preview", right_click(300, 300), pause(300), click(386, 504), open=("README.md",)),
    view("image", open=("logo.svg",)),
    view("table", open=("berths.csv",)),
    # Dialogs and pickers
    view("quick-open", press("ctrl+p"), pause(400), write("ti")),
    view("quick-open-commands", press("ctrl+p"), pause(400), write(">git")),
    view("quick-open-symbols", press("ctrl+p"), pause(400), write("@d")),
    view("theme-picker", press("ctrl+shift+k")),
    view("branches", press("ctrl+shift+b")),
    view("unsaved-changes", write("x"), press("ctrl+w"), config="autosave = false\n"),
    view("ssh-connect", command("Remote: Connect")),
    view("bug-report", command("Help: Report")),
    view("tasks", press("ctrl+alt+r")),
    view("local-history", write("//"), pause(3000), command("Files: Show Local"),
         changing=(("times of the versions", 425, 293, 90, 24), ("times of the versions", 425, 350, 90, 24))),
    # The sidebar
    view("explorer-context-menu", right_click(1718, 237), config=SIDEBAR),
    # A word of one file: several files come in any order.
    view("project-search", press("ctrl+shift+f"), pause(300), write("number")),
    view("projects", press("ctrl+shift+p")),
    view("git", press("ctrl+shift+g")),
    view("git-history", press("ctrl+shift+g"), pause(600), click(1836, 47)),
    view("git-diff", press("ctrl+shift+g"), pause(600), click(1700, 221)),
    view("outline", press("ctrl+shift+e")),
    view("extensions", click(1890, 20), config=SIDEBAR),
    view("problems", command("Problems")),
    view("terminal", press("ctrl+j"), pause(600), write("printf '\\033[31mred \\033[42mgreen\\033[0m\\n'"),
         press("Return")),
    # Agents
    view("agent-dock", prepare=write_chats, config=DOCK),
    view("ai-workspace", press("ctrl+i"), prepare=write_chats),
    view("pull-requests", press("ctrl+i"), pause(400), click(73, 98), prepare=write_chats),
    view("pull-request", press("ctrl+i"), pause(400), click(73, 98), pause(1000), click(1000, 100),
         prepare=write_chats),
    view("actions", press("ctrl+i"), pause(400), click(57, 127), prepare=write_chats),
    view("pilot", press("ctrl+alt+p"), prepare=write_pilot),
    view("routines", press("ctrl+i"), pause(400), click(60, 185), prepare=write_pilot),
    view("routine-new", press("ctrl+i"), pause(400), click(60, 185), pause(500), click(1832, 53), prepare=write_pilot,
         changing=(("today's weekday and day of the month", 870, 338, 520, 30),)),
    # Settings
    settings("editor"),
    *(settings(name, click(560, y)) for name, y in SETTINGS.items()),
    settings("remote", Mouse(560, 700), Wheel(10), click(560, 803)),
    settings("application", Mouse(560, 700), Wheel(10), click(560, 832)),
)
