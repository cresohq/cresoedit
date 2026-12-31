# Website texts

[edit.creso.dev](https://edit.creso.dev) builds its pages about Creso Pilot, agents, themes, extensions, privacy, Linux, Windows, and building from source from this file (`scripts/sync.py` in [`cresohq/website`](https://github.com/cresohq/website)). Keep it accurate when one of these topics changes, and keep the headings and the table of agents as they are: the website looks for them. It puts the current version into the download links by itself.

## Creso Pilot

**Label an issue. Press Play. Get a pull request.** Open the AI workspace (`⌘I`, `Ctrl+I` on Linux and Windows) → **Creso Pilot** and press **Play**. The Pilot picks the repository's issues labeled `agent:ready` (`priority` first, then oldest, waiting for `Depends on #N`), runs each one in its own Git worktree as a normal agent chat you can follow live, and ends with an open PR or a merge into the base branch.

![The Creso Pilot view while it runs: Claude Code works on one issue, three more wait in the queue, two have an open pull request, and one manual test is left.](media/creso-pilot.webp)

- **Provider fallback.** Put several agents in order. If one hits its usage limit or fails, the next continues the same issue in the same chat; when none is available, the Pilot waits and retries.
- **Product questions stay yours.** When an issue leaves something open, the agent asks on the issue, labels it `agent:blocked`, and the Pilot moves on.
- **Manual test notes.** When a check needs you, the agent writes down what to try and why. Tick it off in the Pilot view.
- **Control it from your phone.** Start, pause, and stop the Pilot from the Remote Companion, and get a desktop notification on macOS and Linux when an issue is done.

**Review and merge in the same window.** The **Pull requests** view lists the repository's open PRs with checks and review state. Read the description and changed files, comment, approve, or merge. **Review with agent** has any agent review the PR and posts its findings as one review comment. When a merge fails because of conflicts, **Fix and merge with agent** resolves them in a separate worktree, runs the checks, and merges.

![The Pull requests view in the AI workspace listing six open pull requests with their branches, checks, and review state.](media/pull-requests.webp)

**Watch your CI next to the code.** The **Actions** view lists the latest GitHub Actions runs with workflow, branch, commit, and status. Open a run to see its jobs and failed steps, read or copy a job's log, rerun failed jobs, cancel a run, or start a `workflow_dispatch` workflow with its inputs. Every action asks you to confirm first.

Everything goes through the GitHub CLI (`gh`). Pull requests and Actions load only while their views are open, and the Pilot does nothing until you press **Play**. It needs CresoEdit to be open. See the [Creso Pilot guide](creso-pilot.md).

## Agents

**Two ways to work with an agent.** Open the dock with `⌘L` (`Ctrl+L` on Linux and Windows) to keep the chat next to your code, or press `⌘I` (`Ctrl+I`) to give the agent the whole window. Attach the current file or a selection with `⌘⇧L` (`Ctrl+Shift+L`).

**Switch providers or accounts inside the chat.** Change the provider from the chat header and keep the same tab; your next message carries recent history for context. Codex, Cursor, Claude Code, Copilot, Qwen Code, and Grok also support isolated profiles, so you can sign into each account once and pick it from the chat's account menu.

![The full-window AI workspace with a finished Claude Code chat, its tool calls and changed file, two more chats in the list, and buttons for all nine agents along the top.](media/agents.webp)

- **Agents keep working without the window.** On macOS and Linux, you can quit, update, or restart CresoEdit while an agent works, and the chat shows what happened when you are back. On Windows, agents end with the last open CresoEdit or `cresocli`.
- **One agent can ask another.** Allow agents under **Settings → AI → Delegation** and click the delegation icon in the chat header. A Codex chat can then have Claude Code review its changes, for example.
- **See what changed.** A bar above the composer lists every file the chat edited, with live `+added / −removed` counts. Undo the edits of a single message, or rewind a Codex chat.
- **Reuse your prompts.** Type `/` to insert a saved skill or run an agent command such as Claude Code's `/compact` or Codex `/review`.
- **Use your own models.** Add a server such as LM Studio or llama.cpp under **Settings → Providers → Custom servers**. Claude Code, Codex, OpenCode, Copilot, and Qwen Code can then run on its models. Claude Code needs a server with the Anthropic Messages API, Codex one with the Responses API. **Local models** on the same page sets up Ollama.
- **Routines run prompts on a schedule.** "Every weekday at 08:00" or every two weeks on Monday and Thursday: each run starts a new full-auto chat in the project or its own worktree, with its own agent, model, and thinking, and falls back to the Creso Pilot providers when a usage limit is hit. Set them up under **Routines** in the AI workspace. They start while CresoEdit is open.
- **Out of usage? Schedule the next message.** Use the clock in the composer to pick a time. CresoEdit sends it even when the project's window is closed, on macOS and Linux also while CresoEdit itself is closed.
- **Dictate prompts and listen to replies.** Both run on your computer. For dictation, download a Whisper model in **Settings → Speech**, up to **Large Turbo** for the best accuracy when you mix languages. Add names and terms under **Vocabulary** so Whisper spells them right. The voice that reads replies aloud is on the same page. See [speech input](user/speech-input.md).

### Supported agents

Install, update, enable, or disable every CLI under **Settings → Providers**. Expand a provider to manage its accounts. CresoEdit checks the CLIs the first time you use an agent feature and every four hours after that, and installs new versions on its own. Turn that off under **Settings → Application → Updates**.

| Provider | CLI | Multiple accounts | Notes |
| --- | --- | :---: | --- |
| OpenAI Codex | `codex` | ✓ | |
| Google Antigravity | `agy` | via browser sign-in | |
| Cursor Agent | `agent` or `cursor-agent` | ✓ | |
| Claude Code | `claude-agent-acp` | ✓ | CresoEdit downloads a standalone adapter for supported macOS, Linux, and Windows systems. Only the manual `npm` fallback needs Node.js and `npm` |
| OpenCode | `opencode acp` | | Free models work without an account; run `opencode auth login` for other providers |
| Pi | `pi-acp` + `pi` | | CresoEdit downloads the adapter directly from the npm registry without the `npm` CLI. Running it requires Node.js 22.19+, `pi`, and a configured [model](https://docs.pi.dev/latest/models). Pi controls tool permissions |
| GitHub Copilot | `copilot --acp` | ✓ | Needs a Copilot plan (Free included); sign in from **Settings → Providers** |
| Qwen Code | `qwen --acp` | ✓ | Run `qwen` in a terminal and use `/auth` to sign in or connect a model provider |
| xAI Grok Build | `grok agent stdio` | ✓ | Needs SuperGrok, X Premium+, or an `XAI_API_KEY`; sign in from **Settings → Providers** |

Available models, permissions, and account features depend on the provider.

On Windows, CresoEdit installs Claude Code, Codex, Antigravity, and Grok Build for you. It starts agent CLIs only as `.exe` files, so for the others install a version with an `.exe` yourself.

## Remote Companion

| Creso Pilot | Active chats | Live chat | Git status |
| --- | --- | --- | --- |
| ![The Pilot tab on the phone: running, the current issue in testing, the queue, and pull requests that are open.](media/remote-mobile-pilot.webp) | ![The chat list on the phone with Pilot, review, and fix chats and a New Chat button.](media/remote-mobile-chats.webp) | ![An OpenCode conversation on the phone with formatted replies and the message composer.](media/remote-mobile-chat.webp) | ![The Git tab on the phone with the branch and its staged, modified, and untracked files.](media/remote-mobile-git.webp) |

## Themes

**Create your own theme.** Go to **Settings → Appearance → Open themes folder** and save a `.json` file there, for example a copy of the [Obsidian theme JSON](../crates/creso-ui/themes/creso-obsidian.json) with your own name and colors. A theme sets the interface, editor, syntax, and terminal colors, down to the status bar and editor tabs. CresoEdit watches that folder and picks up edits automatically. Use the theme picker to select your theme. The [theme guide](user/themes.md) describes every field of the theme JSON and what CresoEdit uses for values you leave out.

## Extensions

**Let your agent build an extension.** Paste this prompt into Claude Code, Codex, or another agent and say what the extension should do:

```text
Read https://edit.creso.dev/extension-skill.md and build a CresoEdit extension that …
```

Open **Extensions** in the sidebar to browse, install, update, or remove add-ons. Filter with `type:language` for syntax highlighting or `type:extension` for other add-ons. For example, `type:language .py` finds the Python language pack.

![The Extensions sidebar searching for Rust, with the installed Rust language pack shown next to the editor.](media/language-extensions.webp)

- **Tree-sitter language packs** add syntax highlighting to open files as soon as you install them. When you open a file without its pack, CresoEdit offers to install it.
- **Color Picker** ships with CresoEdit and edits color literals directly in your code. **PDF Viewer** opens PDFs in a tab where you zoom, search, copy text, highlight, and rotate, delete, or reorder pages. **Joplin** opens and edits the notes of Joplin Desktop, and creates, renames, and moves notes and notebooks.
- **Creso Tables** opens CSV and TSV files in an editable grid with sorting, filters, and search, and Excel workbooks (`.xlsx`, `.xlsm`) with sheets, formatting, and formulas, keeping macros when you save.
- **Hex Editor** opens binary files with offsets, hex bytes, and text side by side. Overwrite or insert bytes, search for bytes or text, and jump to an offset; only the rows on screen are read, so huge files open at once.
- **Image Editor** crops, rotates, flips, annotates, and resizes images, and compresses them for sharing.
- **GitHub Stars** shows the star count of the project's repository in the status bar.
- **Build your own** in Rust: commands, status bar items, sidebar trees, and full editor tabs that CresoEdit draws while your extension keeps the file and undo. An extension runs only while one of its items or tabs is in use, and up to ten minutes after one of its commands. Editor commands in WebAssembly work too. Install your package from a ZIP to try it locally.
- **Language tools from extensions.** Rust extensions can add Go to Definition, Find References, Rename Symbol, completions, formatting, live linting with quick fixes, and editor decorations, for example as a bridge to a language server. They can also give agent chats their own tools through MCP servers. Community extensions join the signed catalog by pull request to [cresoedit-addons](https://github.com/cresohq/cresoedit-addons).

The online catalog is signed. Native extensions run with your user permissions. [Build an extension](extension-api.md) · [Extension catalog](extension-catalog.md) · [Our extensions](https://github.com/cresohq/cresoedit-extensions)

## Privacy

CresoEdit has **no telemetry or analytics**. Crash reports stay on your computer in the logs folder; **Help → Report a Bug…** drafts a report that you review and paste into GitHub yourself.

CresoEdit only connects to the network for:

| What | Where | When |
| --- | --- | --- |
| App updates | GitHub: the signed Sparkle feed on macOS, the latest release on Linux and Windows | macOS: hourly while open. Linux and Windows: once a day. Turn off under **Settings → Application → Updates** |
| `cresocli` | GitHub | At most once a day when you start a chat in the terminal, to look for a new version (same switch), and when you install or update it |
| Extensions and language packs | GitHub (signed catalog) | Once on each start, to check your installed extensions for updates (turn off under **Settings → Extensions**), and when you browse or install extensions |
| Speech models and the voice (about 1.3 GB) | Hugging Face | Only when you download one |
| Agent CLIs | GitHub for Claude Code, the npm registry for Pi's adapter, and the provider's own install script, release feed, or update check for the others | When you install one. New versions are looked for the first time you use an agent feature, then every four hours, and installed on their own (turn off under **Settings → Application → Updates**) |
| Automatic Git fetches | Configured Git remotes | CresoEdit fetches the upstream every five minutes with the Git panel hidden, every minute when visible, or every 20 seconds when focused. While visible, the panel also fetches all remotes every five minutes |
| Manual Git transfers | The selected Git remote | When you request a fetch, pull, push, or sync |
| GitHub data (Pilot, pull requests, Actions, GitHub Stars) | GitHub, through your own `gh` CLI | While those views are open or the GitHub Stars badge is shown |
| Remote SSH projects | The host you connect to, through your own `ssh` | Only after you connect to a host |
| Another computer with CresoEdit | The address you enter | Only after you connect to it |
| Agent chats | The provider you chose, through its own CLI | When an agent works |
| Your own model servers and Ollama | The address you set up | When you open **Settings → Providers**, list their models, or chat on them |
| Usage limits of your accounts | CresoEdit asks Anthropic, GitHub, Cursor, xAI, or OpenCode directly. For Codex and Antigravity, it asks their CLI | When you open a chat, after an answer, and when you look at or refresh the limits |
| Notifications on your phone | Our server `push.creso.dev`, which passes them on to Google or Apple. They are encrypted for your phone | Only while a paired phone has them turned on |
| FFmpeg | Homebrew or WinGet | Only when you click **Install FFmpeg** |

Agents, extensions, and MCP servers are programs of their own and can open more connections. The Remote Companion is off until you enable it. It serves only the devices you pair, and apart from the phone notifications above, nothing passes through a server of ours.

## Install

### Linux

> **CresoEdit is used every day on Linux and tested on [Omarchy](https://omarchy.org)** (Arch Linux with Hyprland). If something doesn't work on your setup, [open an issue](https://github.com/cresohq/cresoedit/issues/new) or post in [Discussions](https://github.com/cresohq/cresoedit/discussions), and mention your distribution, desktop (Hyprland, GNOME, KDE, …), Wayland or X11, and keyboard. Platform differences are listed in the [Linux port notes](linux-port.md).

<p align="center"><img src="media/linux/editor.png" width="800" alt="CresoEdit on Linux in the Paper theme with a Rust file, the agent dock, and the file tree"></p>

CresoEdit runs natively on Linux under Wayland and X11, on x86_64 and aarch64. Every release offers these downloads per architecture, each with a `.sha256` checksum file:

| Package | Install |
| --- | --- |
| [`CresoEdit-5.0.0-x86_64.AppImage`](https://github.com/cresohq/cresoedit/releases/download/v5.0.0/CresoEdit-5.0.0-x86_64.AppImage) | `chmod +x CresoEdit-*.AppImage`, then run it |
| [`cresoedit_5.0.0_amd64.deb`](https://github.com/cresohq/cresoedit/releases/download/v5.0.0/cresoedit_5.0.0_amd64.deb) | `sudo apt install ./cresoedit_*.deb` (Debian, Ubuntu, and relatives) |
| [`cresoedit-5.0.0-1-x86_64.pkg.tar.zst`](https://github.com/cresohq/cresoedit/releases/download/v5.0.0/cresoedit-5.0.0-1-x86_64.pkg.tar.zst) | `sudo pacman -U ./cresoedit-*.pkg.tar.zst` (Arch, Omarchy, and relatives) |
| [`cresoedit-5.0.0-linux-x86_64.tar.gz`](https://github.com/cresohq/cresoedit/releases/download/v5.0.0/cresoedit-5.0.0-linux-x86_64.tar.gz) | `tar -xzf cresoedit-*.tar.gz -C ~/.local --strip-components=1` puts `cresoedit` into `~/.local/bin` and adds it to the application menu. Start it once with `~/.local/bin/cresoedit` (quit a running CresoEdit first): it writes its full path into the menu entry, so the launcher finds it. Use the full path in your own keybinds, too |

On aarch64, download [`CresoEdit-5.0.0-aarch64.AppImage`](https://github.com/cresohq/cresoedit/releases/download/v5.0.0/CresoEdit-5.0.0-aarch64.AppImage), [`cresoedit_5.0.0_arm64.deb`](https://github.com/cresohq/cresoedit/releases/download/v5.0.0/cresoedit_5.0.0_arm64.deb), [`cresoedit-5.0.0-1-aarch64.pkg.tar.zst`](https://github.com/cresohq/cresoedit/releases/download/v5.0.0/cresoedit-5.0.0-1-aarch64.pkg.tar.zst), or [`cresoedit-5.0.0-linux-aarch64.tar.gz`](https://github.com/cresohq/cresoedit/releases/download/v5.0.0/cresoedit-5.0.0-linux-aarch64.tar.gz). The checksums are on the [release page](https://github.com/cresohq/cresoedit/releases/latest).

The packages need glibc 2.39 or later (for example Ubuntu 24.04, Debian 13, Fedora 40, or a current Arch) and a graphics driver with Vulkan or OpenGL ES. Install `ffmpeg` from your distribution to play videos.

On first start CresoEdit asks which **shortcut style** you want: the usual Linux shortcuts on Ctrl, or the macOS layout with the Super key in place of Cmd. Change it later under **Settings → Keyboard Shortcuts**. `cresoedit <file or folder>` opens the path in the running window.

#### Mac keyboards and the macOS shortcut style

With the macOS style, the Super key acts as Cmd. Mac keyboards that switch between Mac and Windows modes (for example Logitech multi-device keyboards) swap Cmd and Option in Windows mode: the key labeled Cmd sends Alt, so no Cmd shortcut works. Switch the keyboard to its macOS mode, or swap Alt and Super on the desktop:

- **KDE Plasma:** System Settings → Keyboard → Key Bindings → "Alt and Win behavior" → "Alt is swapped with Win".
- **GNOME:** Tweaks → Keyboard → Additional Layout Options → "Alt and Win behavior" → "Alt is swapped with Win".
- **Elsewhere:** the XKB option `altwin:swap_alt_win`.

Desktops bind many Super shortcuts themselves (KDE Plasma: `Super+I` System Settings, `Super+P` displays, `Super+E` Dolphin, `Super+L` lock, `Super+V` clipboard, …), and those win over CresoEdit's. Move them in the desktop's shortcut settings, or turn on **Capture desktop shortcuts** under **Settings → Keyboard Shortcuts** (shown with the macOS style, off by default): on Wayland, while a CresoEdit window is focused, the desktop sends it every key combination, `Super+Tab` included. Click another window to get the desktop shortcuts back (GNOME also restores them with `Super+Esc`). The setting needs Wayland and a compositor that supports it; under X11 it is disabled.

CresoEdit looks for a new release once a day (turn it off under **Settings → Application → Updates**); check manually with **Check for Updates…** in the window menu. An AppImage or `.tar.gz` install downloads the update, verifies its checksum, replaces itself, and offers a restart. A `.deb` install downloads the new package for the system's installer. A pacman install downloads the new package and shows the `pacman -U` command that installs it.

### Windows

If something doesn't work on your PC, [open an issue](https://github.com/cresohq/cresoedit/issues/new) or post in [Discussions](https://github.com/cresohq/cresoedit/discussions), and mention your Windows version, graphics card, and display scaling. Platform differences, known limits, and what has been tested are listed in the [Windows port notes](windows-port.md).

CresoEdit runs natively on Windows x64. Neither download needs admin rights or a Visual C++ runtime, and each has a `.sha256` checksum file on the [release page](https://github.com/cresohq/cresoedit/releases/latest):

| Package | Install |
| --- | --- |
| [`cresoedit-5.0.0-windows-x86_64-setup.exe`](https://github.com/cresohq/cresoedit/releases/download/v5.0.0/cresoedit-5.0.0-windows-x86_64-setup.exe) | Run it. It installs CresoEdit for your Windows user, adds a Start menu entry, and asks before it adds **Open with CresoEdit** to the Explorer menu or `cresoedit` to your `PATH` |
| [`cresoedit-5.0.0-windows-x86_64.zip`](https://github.com/cresohq/cresoedit/releases/download/v5.0.0/cresoedit-5.0.0-windows-x86_64.zip) | Portable: unpack it anywhere and start `CresoEdit\cresoedit.exe` |

The packages have no Windows publisher certificate, so SmartScreen may show **Windows protected your PC** at the first start: choose **More info → Run anyway**.

**Smart App Control**, which is often on by default on newer Windows 11 PCs, can block CresoEdit completely, without a **Run anyway** button. Windows has no exception for single apps: CresoEdit then runs only with Smart App Control turned off (**Windows Security → App & browser control → Smart App Control settings**), which lowers the protection for every app on the PC. On an up-to-date Windows 11 you can turn it on again later without reinstalling. If you are not sure, leave it on.

Install [Git for Windows](https://git-scm.com/downloads/win) to use the Git panel, the [GitHub CLI](https://cli.github.com) for pull requests and Creso Pilot, and `ffmpeg` to play videos. Terminals start PowerShell; choose another shell under **Settings → Terminal → Shell**.

CresoEdit looks for a new release once a day (turn it off under **Settings → Application → Updates**); check manually with **Check for Updates…** in the window menu. A setup install downloads the update, verifies its signature, and installs it with **Restart and Install**. For the portable ZIP, replace the unpacked folder.

## Build from source

The workspace pins its Rust toolchain in `rust-toolchain.toml`; install it with `rustup`.

**macOS:** install Xcode Command Line Tools and CMake.

**Linux:** install a C/C++ toolchain, Clang, CMake, and the development packages for ALSA, Wayland, X11 (xcb, xkbcommon), fontconfig, and FreeType. At run time CresoEdit also needs a Vulkan or OpenGL ES driver.

```bash
# Debian / Ubuntu
sudo apt install build-essential clang cmake pkg-config \
  libasound2-dev libfontconfig1-dev libfreetype-dev \
  libwayland-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev

# Arch
sudo pacman -S --needed base-devel rustup clang cmake pkgconf alsa-lib wayland libxkbcommon \
  libxkbcommon-x11 libxcb fontconfig freetype2 vulkan-icd-loader vulkan-headers
```

**Windows (x64):** install the Visual Studio Build Tools 2022 with the **Desktop development with C++** workload, CMake, LLVM (for `libclang`), and Git for Windows. Clone with `git clone -c core.autocrlf=false …` and run the scripts in Git Bash. See [CONTRIBUTING.md](../CONTRIBUTING.md) for details.

Then, on any system:

```bash
git clone https://github.com/cresohq/cresoedit.git
cd cresoedit
cargo run --locked -p creso-app
```

Run the checks for what you changed before you open a pull request:

```bash
cargo install --locked cargo-deny --version 0.22.2
./scripts/check.sh --changed
```
