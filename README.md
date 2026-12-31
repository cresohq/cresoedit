<p align="center">
  <img src="docs/media/cresoedit-paper.webp" width="96" height="96" alt="CresoEdit app icon">
</p>

<h1 align="center">CresoEdit</h1>

<p align="center"><strong>English</strong> · <a href="README.zh-CN.md">简体中文</a></p>

<p align="center"><strong>One editor. Multiple AI agents.</strong></p>

<p align="center">
  Run Claude Code and Codex side by side in a native code editor for Linux, macOS, and Windows.
  Review each agent’s changes, undo a single reply, or let Creso Pilot turn GitHub issues into pull requests.
</p>

<p align="center">
  <strong><a href="https://edit.creso.dev/download/#linux">Download for Linux</a></strong>
  · <strong><a href="https://edit.creso.dev/download/#mac">Download for macOS</a></strong>
  · <strong><a href="https://edit.creso.dev/download/#windows">Download for Windows</a></strong>
  · <a href="https://edit.creso.dev/guides/claude-code-and-codex/">Try two agents together</a>
  · <a href="https://edit.creso.dev">Website</a>
  · <a href="#creso-pilot">Creso Pilot</a>
  · <a href="#agents">Agents</a>
  · <a href="#remote-companion">Remote Companion</a>
  · <a href="#editor">Editor</a>
  · <a href="#themes">Themes</a>
  · <a href="#extensions">Extensions</a>
  · <a href="#privacy">Privacy</a>
  · <a href="#build-from-source">Build from source</a>
  · <a href="https://github.com/cresohq/cresoedit/discussions">Feedback / Questions → Discussions</a>
</p>

<p align="center">
  <a href="https://github.com/cresohq/cresoedit/releases/latest"><img src="https://img.shields.io/github/v/release/cresohq/cresoedit?label=release&amp;color=1f6feb" alt="Latest CresoEdit release"></a>
  <a href="https://github.com/cresohq/cresoedit/releases"><img src="https://img.shields.io/github/downloads/cresohq/cresoedit/total?color=1f6feb" alt="Total downloads"></a>
  <a href="https://github.com/cresohq/cresoedit/actions/workflows/ci.yml"><img src="https://github.com/cresohq/cresoedit/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <a href="#install"><img src="https://img.shields.io/badge/macOS-13%2B%20%C2%B7%20Apple%20Silicon-57606a?logo=apple" alt="macOS 13 or later on Apple Silicon"></a>
  <a href="#linux"><img src="https://img.shields.io/badge/Linux-x86__64%20%C2%B7%20aarch64-57606a?logo=linux&amp;logoColor=white" alt="Linux on x86_64 and aarch64"></a>
  <a href="#windows"><img src="https://img.shields.io/badge/Windows-x64-57606a" alt="Windows on x64"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-6e7781" alt="GPL-3.0 License"></a>
  <a href="https://rustyard.store/apps/cresoedit/"><img src="https://rustyard.store/badge.svg" alt="Listed on Rustyard"></a>
  <a href="https://github.com/jaywcjlove/awesome-mac#ides"><img src="https://awesome.re/mentioned-badge.svg" alt="Mentioned in Awesome Mac"></a>
  <a href="https://github.com/abordage/awesome-mac#-50-rising"><img src="https://img.shields.io/badge/mentioned%20in-Awesome%20Mac%20%28abordage%29-8a3d76" alt="Mentioned in Awesome Mac by abordage"></a>
  <a href="https://github.com/serhii-londar/open-source-mac-os-apps#editors"><img src="https://img.shields.io/badge/mentioned%20in-Open%20Source%20Mac%20OS%20Apps-57606a" alt="Mentioned in Open Source Mac OS Apps"></a>
</p>

https://github.com/user-attachments/assets/df954a61-cc7c-46b6-a541-98064b6cec13

## Why CresoEdit?

- **Truly native.** Written in Rust on our own UI kit, [`creso-kit`](kit/README.md), and rendered on the GPU. No Electron, no WebView, and not a VS Code fork.
- **Bring your own agent.** Nine agent CLIs in one chat UI. Turn on the ones you use, switch provider or account mid-conversation, and keep the subscriptions you already have.
- **Agents that ship.** Creso Pilot works through your `agent:ready` issues one by one and ends each with a pull request. Agents review PRs, fix merge conflicts, and write test notes for you.
- **Stays responsive.** File I/O, indexing, search, and Git run in the background, grammars load on demand, and every release is held to [performance budgets](#performance).
- **Local-first and open source.** No telemetry, licensed under the GPL-3.0. The Remote Companion runs on your own network and is off until you turn it on.

![CresoEdit in the Paper theme with a Claude Code chat in the agent dock on the left, a TypeScript file in the editor, and the project files on the right.](docs/media/workspace.webp)

## Creso Pilot

**Label an issue. Press Play. Get a pull request.** Open the AI workspace (`⌘I`, `Ctrl+I` on Linux and Windows) → **Creso Pilot** and press **Play**. The Pilot picks the repository's issues labeled `agent:ready` (`priority` first, then oldest, waiting for `Depends on #N`), runs each one in its own Git worktree as a normal agent chat you can follow live, and ends with an open PR or a merge into the base branch.

![The Creso Pilot view while it runs: Claude Code works on one issue, three more wait in the queue, two have an open pull request, and one manual test is left.](docs/media/creso-pilot.webp)

- **Provider fallback.** Put several agents in order. If one hits its usage limit or fails, the next continues the same issue in the same chat; when none is available, the Pilot waits and retries.
- **Product questions stay yours.** When an issue leaves something open, the agent asks on the issue, labels it `agent:blocked`, and the Pilot moves on.
- **Manual test notes.** When a check needs you, the agent writes down what to try and why. Tick it off in the Pilot view.
- **Control it from your phone.** Start, pause, and stop the Pilot from the Remote Companion, and get a desktop notification on macOS and Linux when an issue is done.

**Review and merge in the same window.** The **Pull requests** view lists the repository's open PRs with checks and review state. Read the description and changed files, comment, approve, or merge. **Review with agent** has any agent review the PR and posts its findings as one review comment. When a merge fails because of conflicts, **Fix and merge with agent** resolves them in a separate worktree, runs the checks, and merges.

![The Pull requests view in the AI workspace listing six open pull requests with their branches, checks, and review state.](docs/media/pull-requests.webp)

**Watch your CI next to the code.** The **Actions** view lists the latest GitHub Actions runs with workflow, branch, commit, and status. Open a run to see its jobs and failed steps, read or copy a job's log, rerun failed jobs, cancel a run, or start a `workflow_dispatch` workflow with its inputs. Every action asks you to confirm first.

Everything goes through the GitHub CLI (`gh`). Pull requests and Actions load only while their views are open, and the Pilot does nothing until you press **Play**. It needs CresoEdit to be open. See the [Creso Pilot guide](docs/creso-pilot.md).

## Agents

**Two ways to work with an agent.** Open the dock with `⌘L` (`Ctrl+L` on Linux and Windows) to keep the chat next to your code, or press `⌘I` (`Ctrl+I`) to give the agent the whole window. Attach the current file or a selection with `⌘⇧L` (`Ctrl+Shift+L`).

**Switch providers or accounts inside the chat.** Change the provider from the chat header and keep the same tab; your next message carries recent history for context. Codex, Cursor, Claude Code, Copilot, Qwen Code, and Grok also support isolated profiles, so you can sign into each account once and pick it from the chat's account menu.

![The full-window AI workspace with a finished Claude Code chat, its tool calls and changed file, two more chats in the list, and buttons for all nine agents along the top.](docs/media/agents.webp)

- **Agents keep working without the window.** On macOS and Linux, you can quit, update, or restart CresoEdit while an agent works, and the chat shows what happened when you are back. On Windows, agents end with the last open CresoEdit or `cresocli`.
- **One agent can ask another.** Allow agents under **Settings → AI → Delegation** and click the delegation icon in the chat header. A Codex chat can then have Claude Code review its changes, for example.
- **See what changed.** A bar above the composer lists every file the chat edited, with live `+added / −removed` counts. Undo the edits of a single message, or rewind a Codex chat.
- **Reuse your prompts.** Type `/` to insert a saved skill or run an agent command such as Claude Code's `/compact` or Codex `/review`.
- **Use your own models.** Add a server such as LM Studio or llama.cpp under **Settings → Providers → Custom servers**. Claude Code, Codex, OpenCode, Copilot, and Qwen Code can then run on its models. Claude Code needs a server with the Anthropic Messages API, Codex one with the Responses API. **Local models** on the same page sets up Ollama.
- **Routines run prompts on a schedule.** "Every weekday at 08:00" or every two weeks on Monday and Thursday: each run starts a new full-auto chat in the project or its own worktree, with its own agent, model, and thinking, and falls back to the Creso Pilot providers when a usage limit is hit. Set them up under **Routines** in the AI workspace. They start while CresoEdit is open.
- **Out of usage? Schedule the next message.** Use the clock in the composer to pick a time. CresoEdit sends it even when the project's window is closed, on macOS and Linux also while CresoEdit itself is closed.
- **Dictate prompts and listen to replies.** Both run on your computer. For dictation, download a Whisper model in **Settings → Speech**, up to **Large Turbo** for the best accuracy when you mix languages. Add names and terms under **Vocabulary** so Whisper spells them right. The voice that reads replies aloud is on the same page. See [speech input](docs/user/speech-input.md).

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

**A future release will remove the web app.** Switch to the [phone app for iPhone, iPad, and Android](https://edit.creso.dev/phone/) or [install CresoEdit on your computer](https://edit.creso.dev/download/). There is no replacement for computers without CresoEdit or Android phones without Google Play.

**Your agents, in your pocket.** Enable **Settings → Remote** and pair your phone or another browser with a one-time QR code. Stream replies, approve tool permissions and plans, attach or paste images into a chat, start new chats, check uncommitted Git files, and control Creso Pilot and routines. Pin a project under **Settings → Remote → Always-Available Projects** to reach it even with its window closed.

**Also while CresoEdit is closed.** On macOS and Linux, your phone stays connected while an agent works. Turn on **Stay reachable while CresoEdit is closed** to reach your chats at any time until you log out. Without the app, `cresocli remote` does the same from a terminal.

| Creso Pilot | Active chats | Live chat | Git status |
| --- | --- | --- | --- |
| ![The Pilot tab on the phone: running, the current issue in testing, the queue, and pull requests that are open.](docs/media/remote-mobile-pilot.webp) | ![The chat list on the phone with Pilot, review, and fix chats and a New Chat button.](docs/media/remote-mobile-chats.webp) | ![An OpenCode conversation on the phone with formatted replies and the message composer.](docs/media/remote-mobile-chat.webp) | ![The Git tab on the phone with the branch and its staged, modified, and untracked files.](docs/media/remote-mobile-git.webp) |

**Private by design.** The Companion is off by default and opens no port until you enable it. Pairing codes expire after two minutes and work once, each device gets its own token (CresoEdit stores only its hash), and you can revoke devices at any time. Use it on your Wi-Fi, over Tailscale, or behind an HTTPS reverse proxy (`nginx`) as an installable web app. See the [Remote Companion guide](docs/remote-companion.md).

**Also as a native app.** Get the [phone app for iPhone, iPad, and Android](https://edit.creso.dev/phone/) to connect several computers, talk to your agents with Live, dictate messages, and get notifications while the app is closed. The iPhone app is free in the [App Store](https://apps.apple.com/app/id6852706717). On Android, anyone can take part in the Google Play test: [join the tester group](https://groups.google.com/g/cresoedit-android-testers/about), then [opt in and install the app](https://play.google.com/apps/testing/dev.creso.edit) ([details](docs/user/remote-companion.md#get-the-android-app-as-a-tester)).

**From another computer.** Choose **Connect to another computer…** in the Projects sidebar to work with the agent chats, Creso Pilot, and routines of a second computer that runs CresoEdit. See [how it works](docs/user/remote-companion.md#open-projects-of-another-computer).

## Editor

- **Quick Open does more than files.** Press `⌘T` (`Ctrl+T` on Linux and Windows) and type `:42` to jump to a line, `@name` for a symbol in the current file, `#name` for a symbol anywhere in the project, `!` for the project's `TODO`, `FIXME`, and `HACK` markers, or `>` for commands.
- **Remote SSH projects.** **File → Connect to SSH Host…** opens a folder on another machine with your SSH config, keys, and agent. Edit and save files there; terminals, tasks, search, Git, and agents run on the host and never fall back to your computer. Unsaved changes survive a dropped connection, and a click on **SSH: user@host** in the status bar reconnects.
- **Go to definition without a language server.** `⌘`-click (`Ctrl`-click on Linux and Windows) or press `F12` on classes, functions, methods, and imports. Hover a symbol for a preview.
- **Fast everyday editing.** Multi-cursor with `⌘D` (`Ctrl+D` on Linux and Windows) and Select All Occurrences, comments with `⌘/` (`Ctrl+/`), folding, snippets, and Format on save. **Edit with Agent** (`⌘⇧I`, `Ctrl+Shift+I`) rewrites a selection as you describe and shows the diff first.
- **See the whole file.** Outline, minimap, indent guides, and optional sticky scroll, whitespace markers, and bracket pair colors.
- **Large files stay smooth.** Multi-megabyte SQL dumps, logs, and minified bundles open and scroll smoothly. Files over 2 MB are shown without syntax colors.
- **Git without leaving the window.** Stage, commit, sync, and publish; switch branches with `⌘⇧B` (`Ctrl+Shift+B` on Linux and Windows); read inline blame; and let your agent write the commit message. Resolve merge conflicts in the editor: take one side, or let an agent propose a solution.
- **Terminal and tasks.** `⌘`-click (`Ctrl`-click on Linux and Windows) a `file:line` in the integrated terminal to open it, and run saved commands such as `cargo test` with `⌘⌥R` (`Ctrl+Alt+R`). Switch named environments (Staging, Production, …) per project from the status bar; new terminals and tasks pick up their variables.
- **And more.** Split view, Markdown, image, and PDF previews, video and sound playback through your system's FFmpeg, Local History, `.editorconfig` support, customizable shortcuts with an optional Emacs keymap, fonts, file icons, and Workspace Profiles that switch layout, theme, and shortcuts per project.

![The Git branch switcher with search, local and remote branches with their last commit, and a New branch button.](docs/media/git-branch-switcher.webp)

## Themes

**19 built-in themes, from Obsidian to Paper.** Use `⌘⇧K` (`Ctrl+Shift+K` on Linux and Windows) to preview a theme in your workspace. Choose deep blacks, warm browns, light palettes, low-glare Matte lights, or high contrast. The editor and terminal both follow the selected theme.

![All 19 CresoEdit themes side by side: Daylight, Paper, Matcha Light, Linen, Mist, Sage, Dusk Rose, E-Ink, Sand, One Dark, Obsidian, Espresso, Forest, Arctic, Abyssal, Neon Noir, Sakura Night, Graphite, and Carbon High Contrast.](docs/media/themes-overview.webp)

**Matte light themes** (filter by the `Matte` badge in the theme picker): Creso Linen, Creso Mist, Creso Sage, Creso Dusk Rose, Creso E-Ink, and Creso Sand.

<details>
<summary>Theme screenshots</summary>

### Light themes

| Daylight | Paper | Matcha Light |
| --- | --- | --- |
| ![Creso Daylight](docs/media/theme-daylight.webp) | ![Creso Paper](docs/media/theme-paper.webp) | ![Creso Matcha Light](docs/media/theme-mint.webp) |

### Matte light themes

| Linen | Mist | Sage |
| --- | --- | --- |
| ![Creso Linen](docs/media/theme-linen.webp) | ![Creso Mist](docs/media/theme-mist.webp) | ![Creso Sage](docs/media/theme-sage.webp) |

| Dusk Rose | E-Ink | Sand |
| --- | --- | --- |
| ![Creso Dusk Rose](docs/media/theme-dusk-rose.webp) | ![Creso E-Ink](docs/media/theme-e-ink.webp) | ![Creso Sand](docs/media/theme-sand.webp) |

### Dark themes

| | |
| --- | --- |
| ![Creso One Dark](docs/media/theme-one-dark.webp)<br>**One Dark** | ![Creso Obsidian](docs/media/theme-obsidian.webp)<br>**Obsidian** |
| ![Creso Espresso](docs/media/theme-warm.webp)<br>**Espresso** | ![Creso Forest](docs/media/theme-forest.webp)<br>**Forest** |
| ![Creso Arctic](docs/media/theme-arctic.webp)<br>**Arctic** | ![Creso Abyssal](docs/media/theme-abyssal.webp)<br>**Abyssal** |
| ![Creso Neon Noir](docs/media/theme-purple.webp)<br>**Neon Noir** | ![Creso Sakura Night](docs/media/theme-sakura-night.webp)<br>**Sakura Night** |
| ![Creso Graphite](docs/media/theme-graphite.webp)<br>**Graphite** | ![Creso Carbon High Contrast](docs/media/theme-carbon-high-contrast.webp)<br>**Carbon High Contrast** |

</details>

**Create your own theme.** Go to **Settings → Appearance → Open themes folder** and save a `.json` file there, for example a copy of the [Obsidian theme JSON](crates/creso-ui/themes/creso-obsidian.json) with your own name and colors. A theme sets the interface, editor, syntax, and terminal colors, down to the status bar and editor tabs. CresoEdit watches that folder and picks up edits automatically. Use the theme picker to select your theme. The [theme guide](docs/user/themes.md) describes every field of the theme JSON and what CresoEdit uses for values you leave out.

## Extensions

Open **Extensions** in the sidebar to browse, install, update, or remove add-ons. Filter with `type:language` for syntax highlighting or `type:extension` for other add-ons. For example, `type:language .py` finds the Python language pack.

![The Extensions sidebar searching for Rust, with the installed Rust language pack shown next to the editor.](docs/media/language-extensions.webp)

- **Tree-sitter language packs** add syntax highlighting to open files as soon as you install them. When you open a file without its pack, CresoEdit offers to install it.
- **Color Picker** ships with CresoEdit and edits color literals directly in your code. **PDF Viewer** opens PDFs in a tab where you zoom, search, copy text, highlight, and rotate, delete, or reorder pages. **Joplin** opens and edits the notes of Joplin Desktop, and creates, renames, and moves notes and notebooks.
- **Creso Tables** opens CSV and TSV files in an editable grid with sorting, filters, and search, and Excel workbooks (`.xlsx`, `.xlsm`) with sheets, formatting, and formulas, keeping macros when you save.
- **Hex Editor** opens binary files with offsets, hex bytes, and text side by side. Overwrite or insert bytes, search for bytes or text, and jump to an offset; only the rows on screen are read, so huge files open at once.
- **Image Editor** crops, rotates, flips, annotates, and resizes images, and compresses them for sharing.
- **GitHub Stars** shows the star count of the project's repository in the status bar.
- **Build your own** in Rust: commands, status bar items, sidebar trees, and full editor tabs that CresoEdit draws while your extension keeps the file and undo. An extension runs only while one of its items or tabs is in use, and up to ten minutes after one of its commands. Editor commands in WebAssembly work too. Install your package from a ZIP to try it locally.
- **Language tools from extensions.** Rust extensions can add Go to Definition, Find References, Rename Symbol, completions, formatting, live linting with quick fixes, and editor decorations, for example as a bridge to a language server. They can also give agent chats their own tools through MCP servers. Community extensions join the signed catalog by pull request to [cresoedit-addons](https://github.com/cresohq/cresoedit-addons).

The online catalog is signed. Native extensions run with your user permissions. [Build an extension](docs/extension-api.md) · [Extension catalog](docs/extension-catalog.md) · [Our extensions](https://github.com/cresohq/cresoedit-extensions)

## Performance

CresoEdit draws its interface on the GPU with its own UI kit, [`creso-kit`](kit/README.md). It grew out of [GPUI](https://www.gpui.rs/), [gpui-kit](https://github.com/longbridge/gpui-kit), and [gpui-fast](https://github.com/longbridge/gpui-fast).

Compared with Zed and VS Code on the same Linux desktop and project (Intel Core Ultra 9 285K, warm start, median of five launches):

| Editor | Code on screen | Memory after 14 s |
| --- | ---: | ---: |
| CresoEdit 5.0.0 | 0.18 s | 97 MiB |
| Zed 1.33.0 | 0.24 s | 258 MiB |
| VS Code 1.151.1 | 0.69 s | 1,195 MiB |

After a bit of real work (ten files open, a terminal run, a project search, one minute idle), median of three runs:

| | CresoEdit | Zed | VS Code |
| --- | ---: | ---: | ---: |
| Project and ten files open | 106 MiB | 276 MiB | 1,266 MiB |
| After two million lines in the terminal | 147 MiB | 324 MiB | 967 MiB |
| After a project search | 164 MiB | 1,514 MiB | 968 MiB |
| One minute later | 164 MiB | 1,514 MiB | 962 MiB |

Memory is the proportional set size of every process the editor started, in CresoEdit including the program that runs your agents. Zed ran without language servers and VS Code without extensions and AI features. CresoEdit's project search lists at most 200 matches, Zed and VS Code listed all 1,100. More: [How fast is CresoEdit?](https://edit.creso.dev/performance/)

Release builds are checked against fixed budgets with `./scripts/bench.sh --check-budgets`:

| Release budget | Limit |
| --- | ---: |
| Startup to first window (median) | ≤ 800 ms |
| Idle memory, whole process tree | ≤ 220 MiB |
| Idle CPU | ≤ 2 % |
| App binary (macOS) | ≤ 75 MiB |

CresoEdit 5.0 needs much less memory than 4.6, including the program that runs your agents. With CresoEdit's own source code open, it went from about 207 to 81 MiB on a Linux PC, and with a chat open as well from about 269 to 146 MB on a Mac. On Linux, the window appears after about 70 instead of 115 ms. Grammars and speech models load only when you first need them.

Methods, project timings, and how to compare editors: [docs/performance.md](docs/performance.md).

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

### macOS

**Homebrew**

```sh
brew install --cask cresohq/tap/cresoedit
```

**Manual download**

1. Download [`CresoEdit-v5.0.0-macOS-arm64.zip`](https://github.com/cresohq/cresoedit/releases/download/v5.0.0/CresoEdit-v5.0.0-macOS-arm64.zip) from the [latest release](https://github.com/cresohq/cresoedit/releases/latest).
2. Unzip it and move `CresoEdit.app` to **Applications**.
3. Open the app in Finder. Release builds are signed with an Apple Developer ID certificate and notarized by Apple.

The release build requires **Apple Silicon and macOS 13 Ventura or later**. Install `git` to use the Git panel and `ffmpeg` (for example with Homebrew) to play videos. An internet connection is required to fetch extensions, speech models, and app updates.

To open files and folders from the Terminal, choose **CresoEdit → Install "cresoedit" Command…** or **Settings → Application → Terminal Command** once (the first-run setup offers it, too); then `cresoedit .` or `cresoedit <file or folder>` opens them in CresoEdit. CresoEdit is also listed under **Open With** in Finder for text files and folders.

CresoEdit checks for updates automatically; check manually with **CresoEdit → Check for Updates…**. Release builds use Sparkle to verify signed updates. See the [changelog](CHANGELOG.md).

### Linux

> **CresoEdit is used every day on Linux and tested on [Omarchy](https://omarchy.org)** (Arch Linux with Hyprland). If something doesn't work on your setup, [open an issue](https://github.com/cresohq/cresoedit/issues/new) or post in [Discussions](https://github.com/cresohq/cresoedit/discussions), and mention your distribution, desktop (Hyprland, GNOME, KDE, …), Wayland or X11, and keyboard. Platform differences are listed in the [Linux port notes](docs/linux-port.md).

<p align="center"><img src="docs/media/linux/editor.png" width="800" alt="CresoEdit on Linux in the Paper theme with a Rust file, the agent dock, and the file tree"></p>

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

If something doesn't work on your PC, [open an issue](https://github.com/cresohq/cresoedit/issues/new) or post in [Discussions](https://github.com/cresohq/cresoedit/discussions), and mention your Windows version, graphics card, and display scaling. Platform differences, known limits, and what has been tested are listed in the [Windows port notes](docs/windows-port.md).

CresoEdit runs natively on Windows x64. Neither download needs admin rights or a Visual C++ runtime, and each has a `.sha256` checksum file on the [release page](https://github.com/cresohq/cresoedit/releases/latest):

| Package | Install |
| --- | --- |
| [`cresoedit-5.0.0-windows-x86_64-setup.exe`](https://github.com/cresohq/cresoedit/releases/download/v5.0.0/cresoedit-5.0.0-windows-x86_64-setup.exe) | Run it. It installs CresoEdit for your Windows user, adds a Start menu entry, and asks before it adds **Open with CresoEdit** to the Explorer menu or `cresoedit` to your `PATH` |
| [`cresoedit-5.0.0-windows-x86_64.zip`](https://github.com/cresohq/cresoedit/releases/download/v5.0.0/cresoedit-5.0.0-windows-x86_64.zip) | Portable: unpack it anywhere and start `CresoEdit\cresoedit.exe` |

The packages have no Windows publisher certificate, so SmartScreen may show **Windows protected your PC** at the first start: choose **More info → Run anyway**.

**Smart App Control**, which is often on by default on newer Windows 11 PCs, can block CresoEdit completely, without a **Run anyway** button. Windows has no exception for single apps: CresoEdit then runs only with Smart App Control turned off (**Windows Security → App & browser control → Smart App Control settings**), which lowers the protection for every app on the PC. On an up-to-date Windows 11 you can turn it on again later without reinstalling. If you are not sure, leave it on.

Install [Git for Windows](https://git-scm.com/downloads/win) to use the Git panel, the [GitHub CLI](https://cli.github.com) for pull requests and Creso Pilot, and `ffmpeg` to play videos. Terminals start PowerShell; choose another shell under **Settings → Terminal → Shell**.

CresoEdit looks for a new release once a day (turn it off under **Settings → Application → Updates**); check manually with **Check for Updates…** in the window menu. A setup install downloads the update, verifies its signature, and installs it with **Restart and Install**. For the portable ZIP, replace the unpacked folder.

### `cresocli` for the terminal

`cresocli` starts an agent chat in a terminal on macOS, Linux, and Windows, without the CresoEdit app or a display, for example over SSH. It uses your agent CLIs and accounts and shows the same chats as the app, live. With `cresocli remote`, you follow them on your phone. Install it in the app under **Settings → Application → Terminal Command**, with `brew install cresohq/tap/cresocli`, or as a download: [Agent chat in the terminal](docs/user/cli.md) describes all three, and what is still missing.

## Keyboard shortcuts

| macOS | Linux / Windows | Action |
| --- | --- | --- |
| `⌘P` / `⌘T` | `Ctrl+P` / `Ctrl+T` | Quick Open (files, `:line`, `@symbol`, `#symbol`, `!` TODOs, `>` commands) |
| `⌘⇧F` | `Ctrl+Shift+F` | Search project contents |
| `⌘⇧B` | `Ctrl+Shift+B` | Open the Git branch switcher |
| `⌘\` | `Ctrl+\` | Toggle split view |
| `⌘L` | `Ctrl+L` | Toggle the agent dock or return to it from the full-window agent workspace |
| `⌘I` | `Ctrl+I` | Toggle the full-window agent workspace |
| `⌘⌥P` | `Ctrl+Alt+P` | Open Creso Pilot (again: close the agent workspace) |
| `⌘Y` | `Ctrl+J` | Toggle the terminal |
| `⌘⌥R` | `Ctrl+Alt+R` | Run a saved project task |
| `⌘D` | `Ctrl+D` | Select the next occurrence |
| `⌘/` | `Ctrl+/` | Toggle line comment |
| `F12` / `⌘`-click | `F12` / `Ctrl`-click | Go to definition |
| `⌘⇧W` | `Ctrl+Shift+W` | Reopen closed tab |
| `⌘⇧K` | `Ctrl+Shift+K` | Preview and select a theme |
| `⌘,` | `Ctrl+,` | Open settings |

See and change every shortcut under **Settings → Keyboard Shortcuts**, where an action can have several keys. Cursor movement and basic editing keys can be changed there too, and **Keymap preset → Emacs** adds the common Emacs keys, such as `C-f`, `C-a`, `C-x C-s`, and `M-x`. On macOS, the Cmd shortcuts stay; terminal panes keep sending these keys to the shell. The second column shows the usual Linux shortcuts on Ctrl, which Windows always uses. With the macOS shortcut style, Linux uses the macOS keys with Super in place of `⌘` (and `⌥` as Alt), and the terminal copies and pastes with Ctrl+Shift+C / Ctrl+Shift+V.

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

**Windows (x64):** install the Visual Studio Build Tools 2022 with the **Desktop development with C++** workload, CMake, LLVM (for `libclang`), and Git for Windows. Clone with `git clone -c core.autocrlf=false …` and run the scripts in Git Bash. See [CONTRIBUTING.md](CONTRIBUTING.md) for details.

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

## Contributing

Bug reports, fixes, and new language packs are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md); the detailed code rules are in [AGENTS.md](AGENTS.md). Report security problems privately as described in [SECURITY.md](SECURITY.md).

Maintainers: local app bundles, signed releases, and Sparkle updates are documented in [docs/releasing.md](docs/releasing.md).

## License

Copyright © 2026 CresoHQ and contributors. CresoEdit is free software under the [GNU General Public License v3.0 or later](LICENSE).

The extension SDK ([`crates/creso-extension-api`](crates/creso-extension-api)), its examples, and the extension template are licensed differently: under the [MIT license](crates/creso-extension-api/LICENSE-MIT) or the [Apache License 2.0](crates/creso-extension-api/LICENSE-APACHE), at your option, so extensions can use any license.

The phone app ([`mobile/`](mobile/README.md)) is under the GPL-3.0-or-later as well, with [additional permissions](mobile/LICENSE) that allow distributing it through app stores.

[GPL-3.0-or-later](LICENSE) · [Third-party notices](licenses/README.md)
