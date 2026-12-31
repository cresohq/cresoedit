# Contributing to CresoEdit

Thanks for helping. Bug reports, focused fixes, and new language packs or extensions are all welcome.

## Before you start

- **Bugs and ideas:** use **Help → Report a Bug…** in CresoEdit. It drafts a report with your versions and optional local diagnostics that you can paste into a new [issue](https://github.com/cresohq/cresoedit/issues). Add steps to reproduce.
- **Security problems:** report them privately as described in [SECURITY.md](SECURITY.md).
- **Larger changes:** open an issue first so we can agree on the approach before you invest time.
- **Our extensions** (Color Picker, GitHub Stars, Hex Editor, Image Editor, Joplin, PDF Viewer, Tables) live in [`cresohq/cresoedit-extensions`](https://github.com/cresohq/cresoedit-extensions). Report their problems and send their pull requests there.
- **The extension catalog** is in [`cresohq/cresoedit-addons`](https://github.com/cresohq/cresoedit-addons). To publish an extension of your own, see the [extension guide](docs/extension-api.md).

## Set up

The workspace pins its Rust toolchain in `rust-toolchain.toml`, so `rustup` picks the right version automatically.

**macOS:** install Xcode Command Line Tools, CMake, and `rustup`.

**Linux:** install `rustup`, a C/C++ toolchain, Clang, CMake, and the development packages for ALSA, Wayland, X11 (xcb, xkbcommon), fontconfig, and FreeType. At run time CresoEdit also needs a Vulkan or OpenGL ES driver.

```bash
# Debian / Ubuntu
sudo apt install build-essential clang cmake pkg-config \
  libasound2-dev libfontconfig1-dev libfreetype-dev \
  libwayland-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev

# Arch
sudo pacman -S --needed base-devel rustup clang cmake pkgconf alsa-lib wayland libxkbcommon \
  libxkbcommon-x11 libxcb fontconfig freetype2 vulkan-icd-loader vulkan-headers
```

**Windows 11 (x64):** install [Visual Studio Build Tools 2022](https://visualstudio.microsoft.com/downloads/) with the **Desktop development with C++** workload, `rustup`, CMake, LLVM (for `libclang`), and Git for Windows. The scripts in `scripts/` run in Git Bash and also need Python 3 and Node 22. Keep the line endings of the repository, or shell scripts and byte-exact tests fail: clone with `git clone -c core.autocrlf=false …`. See [CresoEdit on Windows](docs/windows-port.md) for what differs there.

Then, on every system:

```bash
git clone https://github.com/cresohq/cresoedit.git
cd cresoedit
cargo run --locked -p creso-app
cargo install --locked cargo-deny --version 0.22.2
```

A debug build never touches the chats and data of an installed CresoEdit. It keeps its own next to them, in `cresoedit-dev` instead of `cresoedit`: `~/.local/share/`, `~/.local/state/`, `~/.cache/`, and `$XDG_RUNTIME_DIR/` on Linux, `~/Library/Application Support/` and `~/Library/Caches/` on macOS, `%APPDATA%` and `%LOCALAPPDATA%` on Windows. The log of the editor names the folders at the start. It shares the settings folder (`config.toml`, projects, agent accounts, themes) with the installed app; to keep that apart too, start it with a throwaway `XDG_CONFIG_HOME` (Linux), `HOME` (macOS), or `CRESO_DEBUG_PROFILE` (Windows).

## Workspace layout

| Crate | Responsibility |
| --- | --- |
| `creso-core` | Editor and domain logic without UI dependencies |
| `creso-projects` | Projects, file-tree index, Quick Open search, file watcher |
| `creso-git` | Git status, diffs, branches, stage/commit/push/pull, worktrees, gutter markers |
| `creso-github` | GitHub through the `gh` CLI: pull requests, issues, Actions runs |
| `creso-history` | Local file history |
| `creso-pilot` | Creso Pilot and Routines without UI: queue, provider fallback, run state, storage |
| `creso-terminal` | PTY sessions and VT100 emulation |
| `creso-agents` | Agent hub, ACP/Codex protocols, chats, profiles, CLI manager |
| `creso-extensions`, `creso-extension-api` | Extensions, signed catalog, editor API |
| `creso-chats` | Agents and chats without UI: sessions, turns, queues, accounts, limits, archive, saving |
| `creso-chats-client` | How programs that show chats talk to `creso-chats`: commands, changes, and their copy of the chats |
| `creso-speech` | Whisper dictation, model downloads |
| `creso-live` | Live calls: spoken conversation between the phone app and an agent |
| `creso-remote` | Remote Companion server for the phone app and other computers |
| `creso-media` | Video playback through the system `ffmpeg`/`ffprobe` |
| `creso-ssh` | Remote projects over SSH |
| `creso-setup` | Per-user Windows setup program (install, upgrade, uninstall) |
| `creso-update` | In-app updates for the Linux packages, and `cresocli update` |
| `creso-ui` | Native GPU UI on `creso-kit`, window and workspace |
| `creso-ui-shared` | Shared UI actions, presentation helpers, and UI state |
| `creso-ui-chat` | The chat panel: conversation, message field, chat tabs, dictation, and the agent accounts in the settings |
| `creso-ui-agents`, `creso-ui-extensions`, `creso-ui-git`, `creso-ui-pilot`, `creso-ui-terminal` | The chats in the editor, extension views, Git and GitHub views, Pilot and Routines, and the terminal panel |
| `creso-cli` | Agent chat in the terminal (`cresocli`), without GPUI |
| `creso-app` | Thin binary entrypoint |

The UI kit is in `kit/`, in crates called `creso-kit*`. It grew out of GPUI, GPUI Fast, and GPUI Kit, and knows nothing about the app; see [kit/README.md](kit/README.md).

Only `creso-ui` and the `creso-ui-*` crates may depend on the kit. Keep logic in library crates or in small, GPUI-free modules inside the UI crates so it can be unit-tested.

## Ground rules

The complete rules are in [AGENTS.md](AGENTS.md). In short:

- **Native only.** No WebView, Electron, or JavaScript application logic.
- **Never block the UI thread.** File I/O, directory walks, Git, and subprocesses run on the background executor.
- **No shortcuts.** No `unsafe`, `unwrap`/`expect`/`panic!`, unchecked indexing, `println!`, or `#[allow(...)]`. Use `Result` and `tracing`.
- **Small files.** Source files stay under 800 lines. Large test suites go in a sibling `tests.rs`.
- **Tests.** New or changed logic ships with unit tests (and property tests for data-structure-heavy code).
- **Changelog.** User-visible changes get a short bullet under **Unreleased** in [CHANGELOG.md](CHANGELOG.md).
- **User docs.** New or changed settings, shortcuts, and features update the user documentation in [docs/user/](docs/user/README.md).

## Before you open a pull request

```bash
./scripts/check.sh --changed
```

It runs `rustfmt`, Clippy with `-D warnings`, rustdoc, and the tests for the packages you changed and those that depend on them, and the file-size, asset, and anti-shortcut guards for the whole repository. Only a final `QUICK CHECKS PASSED.` line means that everything is green. CI runs the full check (`./scripts/check.sh`) on your pull request.

Keep pull requests focused on one change and describe what a user notices.

## License

By contributing, you agree that your contributions are licensed under the [GNU General Public License v3.0 or later](LICENSE).

Contributions to the phone app in `mobile/` are licensed under the same license **with the additional permissions in [`mobile/LICENSE`](mobile/LICENSE)**, which allow distributing the app through app stores. Copy code or assets from other parts of the repository or from other projects into `mobile/` only if you wrote them, or if their authors or their license allow these terms.
