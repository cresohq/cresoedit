# Getting started

CresoEdit is a native code editor for macOS (Apple Silicon, macOS 13 or later) and Linux (x86_64 and aarch64, Wayland and X11) with built-in agent chats for Claude Code, Codex, and other agent CLIs. It has no telemetry. Shortcuts on this page are the macOS ones; on Linux use Ctrl in place of `⌘` (see the `keyboard-shortcuts` topic).

## Install

- **macOS:** `brew install --cask cresohq/tap/cresoedit`, or download the ZIP from the latest GitHub release and move `CresoEdit.app` to Applications.
- **Linux:** download the AppImage, the `.deb`, or the `.tar.gz` from the latest GitHub release. The packages need glibc 2.39 or later and a Vulkan or OpenGL ES driver.
- **Windows (x64, preview):** releases do not carry a Windows package yet. A local build (`cresoedit-X.Y.Z-windows-x86_64.zip`, see `docs/releasing.md` in the repository) is a folder to unpack anywhere: start `CresoEdit\cresoedit.exe`. It needs no installer and no Visual C++ runtime, and it is not signed, so Windows SmartScreen may ask before the first start. To use `cresoedit` in a terminal, add the `CresoEdit\bin` folder to your `PATH`.
- Optional tools: `git` for the Git panel, `gh` (GitHub CLI) for pull requests and Creso Pilot, `ffmpeg` for video playback (on Windows, `ffmpeg.exe` and `ffprobe.exe` on `PATH`), and the agent CLIs you want to use.

## First start

The first-run setup asks for your default coding agent (and installs missing agent CLIs), your Git commit identity, optional official extensions, and on Linux the shortcut style. Run it again any time with **Help → Run Setup Again**.

## Opening projects and files

- **Open a folder** with `⌘⇧O` (Open Project Folder) or from a terminal with `cresoedit .` or `cresoedit <file or folder>`. On macOS, install the command once with **CresoEdit → Install "cresoedit" Command…** or **Settings → Application → Terminal Command**. `cresoedit --help` lists the options and `cresoedit --version` prints the version; if these bring up the app on macOS instead, install the command again once to update it. On Linux and Windows, a file or folder opened while CresoEdit runs (`cresoedit <path>`, the file manager, or the Explorer) opens in the running app instead of starting a second one; paths with spaces and non-ASCII characters work. On Windows, the running window may only flash in the taskbar instead of coming to the front.
- **Open a file** with `⌘O`, from the Explorer, or with Quick Open.
- **New window:** `⌘⇧N`. Each window shows one project. The **Projects** sidebar (`⌘⇧P`) lists recent projects.
- **Remote folders:** **File → Connect to SSH Host…** (see the `ssh-projects` topic).

## The window

- **Editor** in the middle, with tabs and an optional split view (`⌘\`).
- **Sidebar** (`⌘B`) with the Explorer, Git (`⌘⇧G`), Outline (`⌘⇧E`), Extensions, and project search (`⌘⇧F`). It docks right by default; the agent dock sits on the other side.
- **Agent dock** (`⌘L`) with your agent chats next to the code, or the **full-window AI workspace** (`⌘I`) with chats, Creso Pilot, Routines, Pull requests, and Actions (see the `agents` topic).
- **Terminal panel** (`⌘Y`, `Ctrl+J` on Linux) with tabs and saved tasks (`⌘⌥R`).
- **Status bar** with the Git branch, commit identity, environment, and optional items. Right-click it to choose items.

## Quick Open and commands

`⌘T` or `⌘P` opens Quick Open:

| Type | Finds |
|---|---|
| a name | files in the project, and open tabs |
| `:42` | line 42 of the current file |
| `@name` | a symbol in the current file |
| `#name` | a symbol anywhere in the project |
| `!` | `TODO`, `FIXME`, and `HACK` markers in the project |
| `>` | commands, for example `>Settings`, `>Skills`, `>Environment`, or `>Workspace Profile: Use …` |

## Editing

- Multi-cursor: `⌘D` selects the next occurrence, `⌘⌃G` all occurrences, `⌘⌥↑`/`⌘⌥↓` add cursors.
- `⌘/` toggles comments, `⌥⇧F` formats the file, `⌥↑`/`⌥↓` move lines, folding with `⌥⌘[` and `⌥⌘]`.
- Go to Definition with `⌘`-click or `F12`, Find References with `⇧F12`, Rename Symbol with `F2`. They work without a language server through the project symbol index; extensions can add language tools.
- **Edit with Agent** (`⌘⇧I`) rewrites the selection (or the current line) as you describe and shows the proposal as a diff to accept or reject.
- Autosave is on by default; see `autosave` in the `settings` topic.
- On Windows, CresoEdit asks before overwriting a read-only file and preserves its read-only attribute. If another program blocks replacement, the status bar reports the file as locked and the tab keeps your changes. Try saving again after the other program releases the file. When your permissions do not allow the save (for example a folder you may not change), the status bar reports "Access is denied" instead.
- Previews for Markdown, images, SVG, and PDF; videos play through the system `ffmpeg`. Large files (multi-megabyte logs, SQL dumps, minified bundles) open and scroll smoothly.

## Themes and look

19 built-in themes. Preview and pick one with `⌘⇧K`; switch between your light and dark theme with `⌘⇧T`. Put your own theme JSON in **Settings → Appearance → Open themes folder**; CresoEdit picks up changes to that folder. Zoom the whole window with `⌘+`, `⌘-`, and `⌘0`.

## Where CresoEdit keeps its files

| What | macOS | Linux | Windows |
|---|---|---|---|
| Settings (`config.toml`) | `~/Library/Application Support/cresoedit/` | `~/.config/cresoedit/` | `%APPDATA%\cresoedit\` |
| Local History, extensions | `~/Library/Application Support/cresoedit/` | `~/.local/share/cresoedit/` | `%APPDATA%\cresoedit\` |
| Logs, window session, Pilot runs, paired devices | `~/Library/Application Support/cresoedit/` | `~/.local/state/cresoedit/` | `%APPDATA%\cresoedit\` |

Crash reports stay in the logs folder. **Help → Report a Bug…** drafts a report you review and paste into GitHub yourself.

## Getting help

Agents in CresoEdit chats can look up this documentation with the built-in `cresoedit` MCP server (`search_docs` and `get_doc`) when **Settings → MCP Servers → Let agents see the editor and other agents** is on. Ask questions and report bugs on GitHub (`cresohq/cresoedit`, Discussions and Issues).
