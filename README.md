<p align="center">
  <img src="docs/media/cresoedit.webp" width="96" height="96" alt="CresoEdit app icon">
</p>

<h1 align="center">CresoEdit</h1>

<p align="center"><strong>Native Mac editing. Your choice of coding agent.</strong></p>

<p align="center">
  A GPU-rendered code editor built in Rust. Edit in splits, work with Git,
  run your terminal, and talk to Codex, Antigravity, Cursor, Claude Code, OpenCode, or Pi
  in the same workspace.
</p>

<p align="center">
  <strong><a href="https://github.com/cresohq/cresoedit/releases/latest">Download for Apple Silicon</a></strong>
  · <a href="#agents">Agents</a>
  · <a href="#remote-companion">Remote Companion</a>
  · <a href="#themes">Themes</a>
  · <a href="#extensions">Extensions</a>
  · <a href="#performance">Performance</a>
  · <a href="#build-from-source">Build from source</a>
</p>

<p align="center">
  <a href="https://github.com/cresohq/cresoedit/releases/latest"><img src="https://img.shields.io/github/v/release/cresohq/cresoedit?label=release&amp;color=1f6feb" alt="Latest CresoEdit release"></a>
  <a href="#install"><img src="https://img.shields.io/badge/macOS-13%2B%20%C2%B7%20Apple%20Silicon-57606a?logo=apple" alt="macOS 13 or later on Apple Silicon"></a>
  <a href="https://www.gpui.rs/"><img src="https://img.shields.io/badge/built%20with-GPUI-0e7490" alt="Built with GPUI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-6e7781" alt="MIT License"></a>
  <a href="https://github.com/jaywcjlove/awesome-mac#ides"><img src="https://awesome.re/mentioned-badge.svg" alt="Mentioned in Awesome Mac"></a>
</p>

https://github.com/user-attachments/assets/d42b5bc1-7b9b-43e2-8300-92ff779b2e4b

## A workspace for the whole change

- **Find the file.** Jump straight to a tab or project file with Quick Open, or search and replace across the project.
- **Stay in context.** Keep related files side by side and run your project's commands in the integrated terminal.
- **Switch branches and review changes.** Open the Git branch switcher with `⌘⇧B`, sync or publish from the status bar, review diffs in the Git sidebar, and toggle inline blame on the active line.
- **Make it yours.** Move the project sidebar to either side and customize keyboard shortcuts, type size, UI zoom, file icons, and themes.

![CresoEdit editing its own Rust source, with the project explorer on the left and a Codex chat docked on the right.](docs/media/workspace.webp)

![The Git branch switcher with search, local and remote branches, and a New branch button.](docs/media/git-branch-switcher.webp)

| Sidebar on the right | Icon pack settings |
| --- | --- |
| ![The project explorer on the right and the agent dock on the left.](docs/media/sidebar-right.webp) | ![Icon settings showing the selected pack and folder icon style.](docs/media/icon-pack-settings.webp) |

## Agents

**Two ways to work with an agent.** Open the sidebar dock with `⌘L` to keep chat next to your code, or press `⌘I` to give the agent the entire workspace. Attach the current file or a selection to either view.

**Switch providers or accounts inside the chat.** Change the provider from the chat header and keep the same tab; your next message carries recent history for context. Codex, Cursor, and Claude Code also support isolated profiles, so you can sign into each account once and choose it from the chat's account menu. Antigravity switches accounts through its browser sign-in.

![The full-window AI workspace with four provider tabs and the Codex menu open to switch between two account profiles.](docs/media/agents.webp)

**Schedule a prompt for later.** Use the clock in the desktop composer to set a time (type the hour and minute, or nudge with ↑/↓). Planned messages send automatically while CresoEdit stays open; turn the feature off under **Settings → Agents**.

**Dictate a prompt. Listen to the reply.** Use the composer microphone for dictation, with a downloadable Whisper model for offline transcription. In **Settings → Speech**, download a Piper voice, then click the speaker icon on a completed assistant reply to hear it read aloud.

![Speech settings with the local Whisper engine, downloadable models, and Piper read-aloud voices.](docs/media/speech-settings.webp)

**Keep your agent CLIs up to date.** CresoEdit checks for CLI updates on startup and every four hours while open. Use **Settings → Agents** to install a missing CLI, update a supported installation, or apply available updates with **Update All**. Sign in with your provider and start a chat from any open project.

| Provider | CLI |
| --- | --- |
| OpenAI Codex | `codex` |
| Google Antigravity | `agy` |
| Cursor Agent | `agent` or `cursor-agent` |
| Claude Code | `claude-agent-acp` via `@agentclientprotocol/claude-agent-acp` |
| OpenCode | `opencode acp` |
| Pi | `pi-acp` with `pi` from `@earendil-works/pi-coding-agent` |

Installing the Claude adapter or Pi from CresoEdit requires Node.js and `npm` (Node.js 22.19 or newer for Pi).
OpenCode can use available free models without an account. Run `opencode auth login` in a terminal to connect another model provider.
Pi needs a configured model. Connect a [local model](https://docs.pi.dev/latest/models) without an account or launch `pi` and use `/login` to connect a model provider. Pi runs tools through its own CLI permissions.
If you installed the CLIs from CresoEdit, their binaries are at `~/.opencode/bin/opencode` and `~/.npm-global/bin/pi`.
Available models, permissions, and account features depend on the provider.

## Remote Companion

**Continue your agent sessions from your phone or another browser.** Enable **Settings → Remote** (off by default, zero background overhead when disabled) and pair a device via one-time QR code or 12-character code.

**Work on multiple projects in parallel.** When you have multiple CresoEdit project windows open at the same time, every open workspace appears in the top project switcher with live working and approval badges — switch between projects in one tap, stream replies, approve tool permissions and full Markdown plans, switch models and runtime options, start new chats, browse archived chats, and inspect uncommitted Git files.

Works directly over your local Wi-Fi without extra infrastructure, or behind an optional HTTPS reverse proxy (`nginx` / `tailscale serve`) as an installable full-screen PWA. See the [Remote Companion Setup Guide](docs/remote-companion.md) for details.

![CresoEdit Remote Companion desktop two-pane layout with project sidebar, active chat list, and live Codex conversation.](docs/media/remote-desktop.webp)

| Active chats & projects | Live chat | New agent chat | Git status |
| --- | --- | --- | --- |
| ![Mobile chat list showing open projects, live working badge, and bottom navigation.](docs/media/remote-mobile-chats.webp) | ![Mobile live chat view with provider/model subtitle and composer.](docs/media/remote-mobile-chat.webp) | ![Mobile new agent chat sheet with provider, profile, and model selection.](docs/media/remote-mobile-new-chat.webp) | ![Mobile Git tab listing current branch, staged changes, and modified files.](docs/media/remote-mobile-git.webp) |

## Themes

**19 built-in themes, from Obsidian to Paper.** Use `⌘⇧K` to preview a theme in your workspace. Choose deep blacks, warm browns, light palettes, low-glare Matte lights, or high contrast. The editor and terminal both follow the selected theme.

### Light themes

| Daylight | Paper | Matcha Light |
| --- | --- | --- |
| ![Creso Daylight](docs/media/theme-daylight.webp) | ![Creso Paper](docs/media/theme-paper.webp) | ![Creso Matcha Light](docs/media/theme-mint.webp) |

**Matte light themes** (filter by the `Matte` badge in the theme picker): Creso Linen, Creso Mist, Creso Sage, Creso Dusk Rose, Creso E-Ink, and Creso Sand.

### Dark themes

| | |
| --- | --- |
| ![Creso One Dark](docs/media/theme-one-dark.webp)<br>**One Dark** | ![Creso Obsidian](docs/media/theme-obsidian.webp)<br>**Obsidian** |
| ![Creso Espresso](docs/media/theme-warm.webp)<br>**Espresso** | ![Creso Forest](docs/media/theme-forest.webp)<br>**Forest** |
| ![Creso Arctic](docs/media/theme-arctic.webp)<br>**Arctic** | ![Creso Abyssal](docs/media/theme-abyssal.webp)<br>**Abyssal** |
| ![Creso Neon Noir](docs/media/theme-purple.webp)<br>**Neon Noir** | ![Creso Sakura Night](docs/media/theme-sakura-night.webp)<br>**Sakura Night** |
| ![Creso Graphite](docs/media/theme-graphite.webp)<br>**Graphite** | ![Creso Carbon High Contrast](docs/media/theme-carbon-high-contrast.webp)<br>**Carbon High Contrast** |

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

**249–250 MiB of resident RAM under terminal load.** These are the per-run medians for the build tested for 1.4.0, down from 383–385 MiB in 1.3.0. Each build ran three 15-second `seq` tests on an Apple M3 Pro with the CresoEdit workspace open. The macOS memory footprint fell from 427–428 MiB to about 383 MiB. [1.4.0 performance notes](CHANGELOG.md#140)

| Operation | Local measurement |
| --- | ---: |
| Index the CresoEdit workspace, about 2,000 files with gitignore | **≈81 ms** |
| Search the workspace for `fn scan_project_tree` | **≈104 ms** |
| Read and count lines in a 50 MiB text file | **≈73 ms** |

The timings are local debug-build measurements from November 29, 2026. Timings vary with the project, machine, and filesystem cache. Release performance budgets: `./scripts/bench.sh --check-budgets`.

```bash
cargo test --locked -p creso-projects --test perf_smoke -- --ignored --test-threads=1
```

For a side-by-side editor comparison, use the same Mac, project, open files, and agent state. Record median time to the first window and process-tree memory (RSS) after 30 seconds. [CresoEdit's startup and memory benchmark](scripts/bench.sh)

## Install

1. Download the `CresoEdit-…-macOS-arm64.zip` asset from the [latest release](https://github.com/cresohq/cresoedit/releases/latest).
2. Unzip it and move `CresoEdit.app` to **Applications**.
3. Open the app in Finder. Release builds are signed with an Apple Developer ID certificate and notarized by Apple.

The release build requires **Apple Silicon and macOS 13 Ventura or later**. Install `git` to use the Git panel. An internet connection is required to fetch extensions, speech models, voices, and app updates. Settings, sessions, chats, and profiles created by 0.x preview builds use older formats and require a fresh setup for 1.0.

Check for updates through **CresoEdit → Check for Updates…** or turn on automatic checks in **Settings → Updates**. Release builds use Sparkle to verify signed updates. See the [changelog](CHANGELOG.md).

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `⌘P` / `⌘T` | Quick Open |
| `⌘⇧F` | Search project contents |
| `⌘⇧B` | Open the Git branch switcher |
| `⌘\` | Toggle split view |
| `⌘L` | Toggle the agent dock or return to it from the full-window agent workspace |
| `⌘I` | Toggle the full-window agent workspace |
| `⌘Y` | Toggle the terminal |
| `⌘⇧K` | Preview and select a theme |
| `⌘,` | Open settings |

## Build from source

Install Xcode Command Line Tools, CMake, and `rustup`. The workspace pins Rust **1.100.1**.

```bash
git clone https://github.com/cresohq/cresoedit.git
cd cresoedit
cargo run --locked -p creso-app
```

<details>
<summary>Development checks and macOS packaging</summary>

```bash
cargo install --locked cargo-deny --version 0.22.2
./scripts/check.sh
```

For a local app bundle, install Python 3 and run:

```bash
cargo install --locked --features cli cargo-about --version 0.9.3
./scripts/bundle-macos.sh
```

The bundle is written to `dist/CresoEdit.app`. Its dependency notices and asset licenses are in `Contents/Resources/Third-Party-Notices/`. Workspace and contribution notes are in [AGENTS.md](AGENTS.md).

</details>

<details>
<summary>Local releases and Sparkle updates</summary>

Build releases on an Apple Silicon Mac with Xcode, a **Developer ID Application** certificate, an Apple `notarytool` Keychain profile, and an authenticated `gh`. The build reads the repository’s `SPARKLE_PUBLIC_KEY` and `CRESO_ADDON_PUBLIC_KEY` variables, signs and notarizes `CresoEdit.app` (including Sparkle and the bundled Color Picker binary), and signs the Sparkle appcast with the key in the macOS Keychain under the `cresohq` account. See [macOS Developer ID Signing & Notarization](docs/macos-signing.md) for certificate and `notarytool` setup (`./scripts/macos-signing.sh check`). If the Sparkle key is on another Mac, import the original key so installed versions can verify the update.

For initial setup of a new update channel, generate the key and register its public half:

```bash
./scripts/build-sparkle.sh
target/sparkle/Release/generate_keys --account cresohq
target/sparkle/Release/generate_keys --account cresohq -p | gh variable set SPARKLE_PUBLIC_KEY -R cresohq/cresoedit
```

### Build a release locally

Commit the workspace version bump, lockfile, and versioned changelog entry on `main`. Run the checks, then tag and push the release commit:

```bash
tag=v1.2.0
./scripts/check.sh &&
git tag -a "$tag" -m "CresoEdit $tag" &&
git push --atomic origin main "refs/tags/$tag"
```

Build and sign the release on your Mac, then create the GitHub draft:

```bash
./scripts/prepare-macos-release.sh
```

The script selects the matching tag, verifies that GitHub has the same commit, and reuses the shared Cargo target directory and cached Sparkle tools. For an earlier tagged commit, it builds from a temporary snapshot and keeps your current branch checked out.

The script saves the ZIP, signed appcast, and release notes under `dist/release/`, uploads them to a draft, and prints its URL. Use `--local-only` to prepare files without creating a draft, or use an existing output directory to skip the build:

```bash
./scripts/prepare-macos-release.sh --draft-only dist/release/v1.2.0.ABC123
```

Open the printed URL, review the draft, and click **Publish release**. GitHub then runs **Sparkle Update Feed**, which copies the signed appcast to the public `sparkle-feed` branch so installed copies can find the update.

</details>

## License

[MIT](LICENSE) · [Third-party notices](licenses/README.md)
