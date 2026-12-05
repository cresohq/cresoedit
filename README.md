<p align="center">
  <img src="docs/media/cresoedit.webp" width="96" height="96" alt="CresoEdit app icon">
</p>

<h1 align="center">CresoEdit</h1>

<p align="center"><strong>Native Mac editing. Your choice of coding agent.</strong></p>

<p align="center">
  A GPU-rendered code editor built in Rust. Edit in splits, work with Git,
  run your terminal, and talk to Codex, Claude Code, Cursor, and more agents
  in the same workspace.
</p>

<p align="center">
  <strong><a href="https://github.com/cresohq/cresoedit/releases/latest">Download for Apple Silicon</a></strong>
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
  <a href="https://www.gpui.rs/"><img src="https://img.shields.io/badge/built%20with-GPUI-0e7490" alt="Built with GPUI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-6e7781" alt="MIT License"></a>
  <a href="https://github.com/jaywcjlove/awesome-mac#ides"><img src="https://awesome.re/mentioned-badge.svg" alt="Mentioned in Awesome Mac"></a>
  <a href="https://github.com/abordage/awesome-mac#-50-rising"><img src="https://img.shields.io/badge/mentioned%20in-Awesome%20Mac%20%28abordage%29-8a3d76" alt="Mentioned in Awesome Mac by abordage"></a>
  <a href="https://github.com/zed-industries/awesome-gpui#developer-tools"><img src="https://img.shields.io/badge/mentioned%20in-Awesome%20GPUI-0e7490" alt="Mentioned in Awesome GPUI"></a>
  <a href="https://github.com/serhii-londar/open-source-mac-os-apps#editors"><img src="https://img.shields.io/badge/mentioned%20in-Open%20Source%20Mac%20OS%20Apps-57606a" alt="Mentioned in Open Source Mac OS Apps"></a>
</p>

https://github.com/user-attachments/assets/d42b5bc1-7b9b-43e2-8300-92ff779b2e4b

## Why CresoEdit?

- **Truly native.** Written in Rust on [GPUI](https://www.gpui.rs/) and rendered on the GPU. No Electron, no WebView, and not a VS Code fork.
- **Bring your own agent.** Six agent CLIs in one chat UI. Switch provider or account mid-conversation and keep using the subscriptions you already have.
- **Stays responsive.** File I/O, indexing, search, and Git run in the background, grammars load on demand, and every release is held to [performance budgets](#performance).
- **Local-first.** No telemetry. The Remote Companion runs on your own network and is off until you turn it on.
- **Open source.** MIT licensed.

![CresoEdit editing its own Rust source, with a Claude Code chat on the left and the project explorer on the right.](docs/media/workspace.webp)

## Agents

**Two ways to work with an agent.** Open the sidebar dock with `⌘L` to keep chat next to your code, or press `⌘I` to give the agent the entire workspace. Attach the current file or a selection to either view.

**Switch providers or accounts inside the chat.** Change the provider from the chat header and keep the same tab; your next message carries recent history for context. Codex, Cursor, and Claude Code also support isolated profiles, so you can sign into each account once and choose it from the chat's account menu.

![The full-window AI workspace with four provider tabs and the Codex menu open to switch between two account profiles.](docs/media/agents.webp)

**Review what the agent changed.** A **Changed files** bar above the composer lists every file the chat edited, with live `+added / −removed` counts. Click a file to open its diff. With Codex, you can also rewind a chat to an earlier message and roll back its file edits.

**Pull requests and Creso Pilot.** In the AI workspace, review and merge the repository's pull requests (or let an agent review them, or fix a failed merge), and let Creso Pilot work through your `agent:ready` GitHub issues one at a time, ending in pull requests. See the [guide](docs/creso-pilot.md).

**Reuse your prompts.** Type `/` in the composer to insert a saved skill, run an agent slash command (for example Claude Code's `/compact` or Codex `/review`), or create a new skill.

**Schedule a prompt for later.** Use the clock in the desktop composer to set a time (type the hour and minute, or nudge with ↑/↓). Planned messages send automatically while CresoEdit is running, even if the project's window is closed. Turn the feature off under **Settings → Agents**.

**Dictate a prompt. Listen to the reply.** Use the composer microphone for dictation, with a downloadable Whisper model for offline transcription. In **Settings → Speech**, download a Piper voice, then click the speaker icon on a completed assistant reply to hear it read aloud.

![Speech settings with the local Whisper engine, downloadable models, and Piper read-aloud voices.](docs/media/speech-settings.webp)

### Supported agents

Install, update, or locate every CLI under **Settings → Agents**. CresoEdit checks for CLI updates on startup and every four hours, and **Update All** applies them at once. Sign in with your provider and start a chat from any open project.

| Provider | CLI | Multiple accounts | Notes |
| --- | --- | :---: | --- |
| OpenAI Codex | `codex` | ✓ | |
| Google Antigravity | `agy` | via browser sign-in | |
| Cursor Agent | `agent` or `cursor-agent` | ✓ | |
| Claude Code | `claude-agent-acp` | ✓ | Installs `@agentclientprotocol/claude-agent-acp`; needs Node.js and `npm` |
| OpenCode | `opencode acp` | | Free models work without an account; run `opencode auth login` for other providers |
| Pi | `pi-acp` + `pi` | | Needs Node.js 22.19+, `npm`, and a configured [model](https://docs.pi.dev/latest/models); tools run through Pi's own permissions |

CLIs installed from CresoEdit live in their default locations, for example `~/.opencode/bin/opencode` and `~/.npm-global/bin/pi`. Available models, permissions, and account features depend on the provider.

## Remote Companion

**Continue your agent sessions from your phone or another browser.** Enable **Settings → Remote** and pair a device with a one-time QR code or 12-character code. The Remote Companion is off by default and opens no port until you enable it.

**Work on multiple projects in parallel.** The project switcher lists open and pinned projects as well as projects with ongoing agent work. Badges show background projects (**BG**), active work, and pending approvals. Pin a project under **Settings → Remote → Always-Available Projects** to keep it available while CresoEdit is running, even when its window is closed. Stream replies, approve tool permissions and plans, switch models, start new chats, browse archived chats, and check uncommitted Git files.

**Secure pairing.** Pairing codes expire after two minutes and work once. Each paired device gets its own random token, CresoEdit stores only its hash, and you can revoke devices at any time.

Use it over your local Wi-Fi without extra infrastructure, or behind an HTTPS reverse proxy (`nginx`, `tailscale serve`) as an installable full-screen web app. See the [Remote Companion guide](docs/remote-companion.md).

![CresoEdit Remote Companion desktop two-pane layout with project sidebar, active chat list, and live Codex conversation.](docs/media/remote-desktop.webp)

| Active chats & projects | Live chat |
| --- | --- |
| ![Mobile chat list showing open projects, live working badge, and bottom navigation.](docs/media/remote-mobile-chats.webp) | ![Mobile live chat view with provider/model subtitle and composer.](docs/media/remote-mobile-chat.webp) |
| **New agent chat** | **Git status** |
| ![Mobile new agent chat sheet with provider, profile, and model selection.](docs/media/remote-mobile-new-chat.webp) | ![Mobile Git tab listing current branch, staged changes, and modified files.](docs/media/remote-mobile-git.webp) |

## A workspace for the whole change

- **Find the file.** Jump straight to a tab or project file with Quick Open, or search and replace across the project.
- **Stay in context.** Keep related files side by side and run your project's commands in the integrated terminal.
- **Switch branches and review changes.** Open the Git branch switcher with `⌘⇧B`, sync or publish from the status bar, review diffs in the Git sidebar, and toggle inline blame on the active line.
- **Make it yours.** Move the project sidebar to either side and customize keyboard shortcuts, type size, UI zoom, file icons, and themes.

![The Git branch switcher with search, local and remote branches, and a New branch button.](docs/media/git-branch-switcher.webp)

| Sidebar on the right | Icon pack settings |
| --- | --- |
| ![The project explorer on the right and the agent dock on the left.](docs/media/sidebar-right.webp) | ![Icon settings showing the selected pack and folder icon style.](docs/media/icon-pack-settings.webp) |

## Editor

- **Quick Open does more than files.** Press `⌘T` and type `:42` or `file:42` to jump to a line, `@name` for a symbol in the current file, `#name` for a symbol anywhere in the project, or `>` for commands.
- **Go to definition without a language server.** `⌘`-click or press `F12` on classes, functions, methods, and imports. Hover a symbol for a preview, and use the breadcrumb bar to see where you are.
- **Fast everyday editing.** Select the next occurrence with `⌘D`, toggle comments with `⌘/`, fold code, and reopen closed tabs with `⌘⇧W`.
- **See the whole file.** Outline sidebar, minimap, indent guides, sticky scroll, and optional whitespace markers and bracket pair colors.
- **Run project tasks.** Save commands such as `cargo test` in `.cresoedit/tasks.toml` and run them with `⌘⌥R`.
- **Large files stay smooth.** Multi-megabyte SQL dumps, logs, and minified bundles open, scroll, and edit without dropped frames.
- **Preview, not just text.** Preview Markdown and images, and compare changed images before and after in the Git sidebar.
- **Local History.** Compare earlier versions of a file and restore one when you need to.
- **Terminal that links back.** `⌘`-click a `file:line` path or stack trace in the integrated terminal to open that line in the editor.
- **Git without leaving the window.** Stage, commit, sync, and publish; work with submodules; read inline blame; and generate commit messages with your agent.
- **Explorer that keeps up.** Drag files in from Finder, paste screenshots straight into a folder, and copy absolute or relative paths from the context menu.

## Themes

**19 built-in themes, from Obsidian to Paper.** Use `⌘⇧K` to preview a theme in your workspace. Choose deep blacks, warm browns, light palettes, low-glare Matte lights, or high contrast. The editor and terminal both follow the selected theme.

![Twelve CresoEdit themes side by side: Daylight, Paper, Matcha Light, One Dark, Obsidian, Espresso, Forest, Arctic, Abyssal, Neon Noir, Sakura Night, and Carbon High Contrast.](docs/media/themes-overview.webp)

**Matte light themes** (filter by the `Matte` badge in the theme picker): Creso Linen, Creso Mist, Creso Sage, Creso Dusk Rose, Creso E-Ink, and Creso Sand.

<details>
<summary>Theme screenshots</summary>

### Light themes

| Daylight | Paper | Matcha Light |
| --- | --- | --- |
| ![Creso Daylight](docs/media/theme-daylight.webp) | ![Creso Paper](docs/media/theme-paper.webp) | ![Creso Matcha Light](docs/media/theme-mint.webp) |

### Dark themes

| | |
| --- | --- |
| ![Creso One Dark](docs/media/theme-one-dark.webp)<br>**One Dark** | ![Creso Obsidian](docs/media/theme-obsidian.webp)<br>**Obsidian** |
| ![Creso Espresso](docs/media/theme-warm.webp)<br>**Espresso** | ![Creso Forest](docs/media/theme-forest.webp)<br>**Forest** |
| ![Creso Arctic](docs/media/theme-arctic.webp)<br>**Arctic** | ![Creso Abyssal](docs/media/theme-abyssal.webp)<br>**Abyssal** |
| ![Creso Neon Noir](docs/media/theme-purple.webp)<br>**Neon Noir** | ![Creso Sakura Night](docs/media/theme-sakura-night.webp)<br>**Sakura Night** |
| ![Creso Graphite](docs/media/theme-graphite.webp)<br>**Graphite** | ![Creso Carbon High Contrast](docs/media/theme-carbon-high-contrast.webp)<br>**Carbon High Contrast** |

</details>

**Create your own theme.** Start with the [Obsidian theme JSON](crates/creso-ui/themes/creso-obsidian.json), rename the theme, and customize the editor, interface, and terminal colors. Go to **Settings → Appearance → Open themes folder** and save your `.json` file there. CresoEdit watches that folder and picks up edits automatically. Use the theme picker to select your theme.

## Extensions

Open **Extensions** in the sidebar to browse, install, update, or remove add-ons. Filter with `type:language` for syntax highlighting or `type:extension` for other add-ons. For example, `type:language .py` finds the Python language pack.

![The Extensions sidebar filtered to type:language, showing installed language packs next to the editor.](docs/media/language-extensions.webp)

- **Tree-sitter language packs** add syntax highlighting to open files as soon as you install them.
- **Color Picker** ships with CresoEdit and edits color literals directly in your code. **Joplin** connects to the Web Clipper service in Joplin Desktop.
- **Build your own** editor commands in WebAssembly or document providers as native extensions. Install your package from a ZIP to try it locally.

The online catalog is signed. Native extensions run with your user permissions. [Extension guide and packaging examples](extensions/README.md)

## Performance

CresoEdit's interface runs on [GPUI](https://www.gpui.rs/) and renders on the GPU. Project indexing, text search, and Git operations run in the background so you can keep editing.

Release builds are checked against fixed budgets with `./scripts/bench.sh --check-budgets`:

| Release budget | Limit |
| --- | ---: |
| Startup to first window (median) | ≤ 800 ms |
| Idle memory, whole process tree | ≤ 220 MiB |
| Idle CPU | ≤ 2 % |
| App binary | ≤ 75 MiB |

Grammars and speech models load only when you first need them. With all 28 language packs installed, they add about 5 MB at startup. Under heavy terminal output, CresoEdit 1.4.0 used about 250 MiB of resident memory on an Apple M3 Pro, down from 385 MiB in 1.3.0.

Methods, project timings, and how to compare editors: [docs/performance.md](docs/performance.md).

## Privacy

CresoEdit has **no telemetry or analytics**. Crash reports stay on your Mac in the logs folder; **Help → Report a Bug…** drafts a report that you review and paste into GitHub yourself.

CresoEdit only connects to the network for:

| What | Where | When |
| --- | --- | --- |
| App updates | GitHub (signed Sparkle feed) | Hourly while open; turn off under **Settings → Application** |
| Extensions and language packs | GitHub (signed catalog) | When you browse or install extensions |
| Speech models and voices | Hugging Face | Only when you download a model or voice |
| Agent CLI versions | Provider release feeds, the npm registry, or the CLI's own update check | On startup and every four hours |
| Agent chats | The provider you chose, through its own CLI | When you send a message |

The Remote Companion serves only your own devices on your network or reverse proxy and stays off until you enable it.

## Install

**Homebrew**

```sh
brew install --cask cresohq/tap/cresoedit
```

**Manual download**

1. Download the `CresoEdit-…-macOS-arm64.zip` asset from the [latest release](https://github.com/cresohq/cresoedit/releases/latest).
2. Unzip it and move `CresoEdit.app` to **Applications**.
3. Open the app in Finder. Release builds are signed with an Apple Developer ID certificate and notarized by Apple.

The release build requires **Apple Silicon and macOS 13 Ventura or later**. Install `git` to use the Git panel. An internet connection is required to fetch extensions, speech models, voices, and app updates.

CresoEdit checks for updates automatically; check manually with **CresoEdit → Check for Updates…**. Release builds use Sparkle to verify signed updates. See the [changelog](CHANGELOG.md).

**Other platforms.** CresoEdit currently ships for Apple Silicon Macs only. A [Linux port](docs/linux-port.md) is planned, followed by [Windows](docs/windows-port.md).

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `⌘P` / `⌘T` | Quick Open (files, `:line`, `@symbol`, `#symbol`, `>` commands) |
| `⌘⇧F` | Search project contents |
| `⌘⇧B` | Open the Git branch switcher |
| `⌘\` | Toggle split view |
| `⌘L` | Toggle the agent dock or return to it from the full-window agent workspace |
| `⌘I` | Toggle the full-window agent workspace |
| `⌘Y` | Toggle the terminal |
| `⌘⌥R` | Run a saved project task |
| `⌘D` | Select the next occurrence |
| `⌘/` | Toggle line comment |
| `F12` / `⌘`-click | Go to definition |
| `⌘⇧W` | Reopen closed tab |
| `⌘⇧K` | Preview and select a theme |
| `⌘,` | Open settings |

See and change every shortcut under **Settings → Keyboard Shortcuts**.

## Build from source

Install Xcode Command Line Tools, CMake, and `rustup`. The workspace pins its Rust toolchain in `rust-toolchain.toml`.

```bash
git clone https://github.com/cresohq/cresoedit.git
cd cresoedit
cargo run --locked -p creso-app
```

Run the full check suite before you open a pull request:

```bash
cargo install --locked cargo-deny --version 0.22.2
./scripts/check.sh
```

## Contributing

Bug reports, fixes, and new language packs are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md); the detailed code rules are in [AGENTS.md](AGENTS.md). Report security problems privately as described in [SECURITY.md](SECURITY.md).

Maintainers: local app bundles, signed releases, and Sparkle updates are documented in [docs/releasing.md](docs/releasing.md).

## License

[MIT](LICENSE) · [Third-party notices](licenses/README.md)
