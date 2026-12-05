# Linux Port Roadmap

Status: **Planned (not started)**

Last checked against the code: **2026-12-05** (`main` at `dbdc679`).

CresoEdit's architecture is mostly ready for Linux. The library crates (`creso-core`, `creso-projects`, `creso-git`, `creso-history`, `creso-terminal`, `creso-agents`, `creso-extensions`, `creso-extension-api`, `creso-remote`) and the `creso-app` entrypoint have no macOS-only code paths, only `#[cfg(unix)]` file-permission helpers and tests. `gpui-kit` (`0.12`, with the `gpui-fast` runtime) supports Linux: Wayland and X11 through `gpui-fast-linux`, rendering through `gpui-fast-wgpu`. The macOS-specific code in `creso-ui` (Sparkle updater, `objc2-*` pasteboard and date-format helpers, Terminal.app launcher) is gated behind `#[cfg(target_os = "macos")]`. The main exception is `creso-speech`, which enables Whisper's Metal backend unconditionally.

This document tracks the tasks needed for first-class Linux support, in three milestones.

## Cross-compile check

Not tried. Only the `aarch64-apple-darwin` target is installed for the pinned toolchain (`rust-toolchain.toml`, Rust 1.100.1), and adding targets is out of scope here. A real check also needs a Linux sysroot for the C/C++ dependencies (`whisper.cpp`, `espeak-ng`, ONNX Runtime, ALSA, Wayland/X11), so it belongs on a Linux machine or CI runner (see Phase 1).

---

## Already Linux-Ready

- **UI runtime:** `gpui-kit` 0.12 enables `gpui-fast-platform` with `wayland` and `font-kit` on all desktop targets, and `x11` through its default features. Note: the workspace dependency (root `Cargo.toml`) keeps `gpui-kit`'s default features, so the older `gpui-pre` runtime is compiled as well. Check on Linux whether both platform backends build, and whether `default-features = false` (plus `component`, `assets`, `x11`) trims the build.
- **Vendored `gpui-base`:** `vendor/gpui-base` (patched via `[patch.crates-io]`, see `vendor/README.md`) only changes long-line shaping and hover/definition handling in the editor. It adds no platform-specific code.
- **Storage paths:** All crates use `dirs::config_dir()` (`~/.config/cresoedit` on Linux), directly or through `creso_core::app_support_dir()`. Speech and TTS models use `dirs::data_dir()` (`~/.local/share/cresoedit/speech-models` and `tts-models`). See Phase 2 for logs and local history.
- **Terminal:** `resolve_shell` in `crates/creso-terminal/src/session.rs` uses `$SHELL`, then `/bin/sh` on non-macOS Unix, and adds `-l` for `zsh`/`bash`/`fish`.
- **Agent CLIs:** `crates/creso-agents/src/cli_manager.rs` runs install/update/login commands through `/bin/sh -c` (works on Linux). It searches `~/.local/bin`, `~/.npm-global/bin`, `~/.volta/bin`, `~/.bun/bin`, `~/.cargo/bin`, `/usr/local/bin`, `/usr/bin`, and the inherited `PATH`, and maps the Antigravity manifest to `linux_amd64` / `linux_arm64` (`antigravity_manifest_platform`). The install commands in `crates/creso-agents/src/model/provider.rs` (`curl … | sh`/`bash`, `npm install -g`) work on Linux. `infer_install_method` only recognizes npm and Homebrew paths (Linuxbrew counts as Homebrew), so CLIs installed by a distro package manager show as "Standalone". The Codex Homebrew update runs `brew upgrade --cask codex` (`cli_manager/update_command.rs`), and casks do not exist on Linuxbrew.
- **Language add-ons:** Tree-sitter language packs are WebAssembly modules and run on any platform (shared Wasmtime engine). Only their build in `.github/workflows/extension-release.yml` downloads macOS `tree-sitter` and `wasi-sdk` binaries; the output is platform-independent.
- **Local history (`creso-history`):** Pure Rust plus `flate2`; Unix permission bits are behind `#[cfg(unix)]`.
- **Remote Companion (`creso-remote`):** The `axum`/`tokio` server, QR codes, and embedded web app are cross-platform. `remote-devices.json` gets `0600` permissions on Unix.
- **Speech capture:** `gpui-component`'s `speech` feature captures microphone audio via `cpal` on all desktop targets. Its system recognizer exists only on macOS (`objc2-speech`) and Windows (WinRT), so Linux relies on CresoEdit's own recognizer. CresoEdit transcribes offline with its own `WhisperRecognizer` (`crates/creso-ui/src/whisper_recognizer.rs`) and plays Piper TTS through `rodio` (`crates/creso-ui/src/tts_player.rs`).
- **Sparkle updater:** Compiled out on non-macOS targets. The `mod updater` declaration (`crates/creso-ui/src/lib.rs`) and every use are gated: `app_state.rs`, `menu.rs`, `settings_modal.rs` (`mod updates`), `settings_modal/application.rs`, `workspace/bootstrap.rs`, `workspace/preferences.rs`, `workspace/toasts.rs`.
- **Clock format:** `crates/creso-ui/src/clock_format.rs` has a non-macOS fallback: there is no OS 12/24-hour preference, so it uses the app setting.
- **Profiler feature:** The optional `profiler` Cargo feature (`creso-app` → `creso-ui` → `gpui-kit/profiler`, see `docs/performance.md`) only adds GPUI frame histograms and is platform-independent. The perf tooling around it (`scripts/bench.sh`, `scripts/bench-winwait.swift`) is macOS-only.

---

## Phase 1: Compiling & Running on Linux

Goal: `cargo build --workspace` and `cargo test --workspace` succeed on Linux (x86_64 and aarch64), and the app launches under Wayland and X11.

- [ ] **Gate the `whisper-rs` Metal feature to macOS**
  - File: `crates/creso-speech/Cargo.toml`
  - `whisper-rs` 0.16 is declared with `default-features = false, features = ["metal"]` for all targets. The Metal backend needs Apple frameworks, so the build is expected to fail on Linux (not verified, see "Cross-compile check").
  - Move the `metal` feature under `[target.'cfg(target_os = "macos")'.dependencies]` and use the CPU backend on Linux first; evaluate `vulkan` or `openblas` later.
  - `crates/creso-speech/build.rs` already returns early when `CARGO_CFG_TARGET_OS != "macos"`.
- [ ] **Verify `piper-rs` (`ort` + `espeak-rs`) on Linux**
  - File: `crates/creso-speech/Cargo.toml` (`piper-rs` 0.2, which pulls in `ort` 2.0.0-rc.12 and `espeak-rs` 0.2)
  - Confirm that ONNX Runtime and `espeak-ng` build and link on common distros (Ubuntu/Debian/Fedora/Arch) and that the runtime library is found at launch.
- [ ] **Fix Linux monospace font fallbacks**
  - File: `crates/creso-core/src/font.rs`
  - `resolve_mono_font` tries `FALLBACKS` (`Geist Mono`, `JetBrains Mono`, `Fira Code`, `SF Mono`, `Menlo`, `Monaco`, `Courier New`) and then `SYSTEM = ".SystemUIFont"`, which only exists on macOS.
  - `available_mono_fonts` already lists `DejaVu Sans Mono` and `Ubuntu Mono` for the settings picker, but they are not used as fallbacks.
  - Add Linux fallbacks (`DejaVu Sans Mono`, `Ubuntu Mono`, `Liberation Mono`, `Noto Sans Mono`, `monospace`) and use a non-macOS `SYSTEM` value on Linux.
- [ ] **Document Linux system build dependencies**
  - `README.md` only says that a Linux port is planned. Add a Linux build section that lists the system packages (for example `libasound2-dev`, `libwayland-dev`, `libxkbcommon-dev`, `libxkbcommon-x11-dev`, `libxcb1-dev`, `libvulkan-dev`, `libfontconfig1-dev`, `cmake`, `clang`, `pkg-config`). Confirm the list with a clean build.
- [ ] **Add a Linux CI job**
  - File: `.github/workflows/ci.yml`
  - The `lint` and `test` jobs run `./scripts/check.sh lint` / `./scripts/check.sh test` on `macos-15`; only `deny` runs on `ubuntu-latest`.
  - Add an `ubuntu-latest` job that runs the same `check.sh` stages, or at least `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo test --locked --workspace`. The render-count check (`scripts/perf-check.sh`) and the size/asset guards are plain Bash/Python and should work unchanged.
  - The `#[cfg(unix)]` tests also run on Linux; check them there: `creso-agents` (`cli_manager/detection_tests.rs`, `hub/tests.rs`, `rewind/tests.rs`, `protocol/jsonrpc/tests.rs`, `protocol/acp/session/tests.rs`), `creso-git` (`tests/worktree_safety.rs`), `creso-core` (`formatter.rs`), `creso-extensions` (`addons.rs`, `host.rs`, `image_api.rs`), `creso-projects` (`tree/import.rs`), and `creso-ui` (`agent_panel/linked_paths.rs`).

---

## Phase 2: Native Linux Desktop UX

Goal: CresoEdit feels native on Linux desktops (GNOME, KDE, tiling WMs) rather than like a macOS port.

### Keybindings & Shortcut Display
- [ ] **Switch default shortcuts from `cmd-*` to `secondary-*`**
  - Files: `crates/creso-ui/src/actions.rs` (35 `"cmd-…"` defaults in `SHORTCUT_SPECS` plus the `"cmd-p"` Quick Open alias), `crates/creso-ui/src/actions/bindings.rs` (`fixed_key_bindings`)
  - Replace the hardcoded `"cmd-…"` strings with GPUI's platform-aware `"secondary-…"` (Cmd on macOS, Ctrl on Linux) where appropriate. No `secondary-` binding exists yet.
  - Review the macOS-only fixed bindings (`cmd-q`, `cmd-m`, `ctrl-cmd-f`, `shift-cmd-left/right`, `cmd-alt-left/right`, and `cmd-z`/`cmd-shift-z` in the editor and sidebar contexts) and define Linux equivalents (for example `F11` for fullscreen, `ctrl-q` to quit, `home`/`end` and `ctrl-left/right`, `ctrl-pagedown`/`ctrl-pageup`).
  - The `ctrl-v` → `Paste` binding for `AgentComposer > Input` is already macOS-only. Check `ctrl-c` / `ctrl-v` / `ctrl-shift-v` in the agent composer (`crates/creso-ui/src/agent_panel/input.rs`).
  - Terminal copy/paste/clear are not key bindings: `TerminalPanel::handle_key_down` (`crates/creso-ui/src/terminal_panel.rs`) checks `modifiers.platform` with `c`/`v`/`k`. On Linux (and Windows) that modifier is Super/Win, so add `Ctrl+Shift+C` / `Ctrl+Shift+V` and a clear shortcut while keeping `Ctrl+C` as SIGINT.
  - Decide how keybinding overrides that users saved as `cmd-…` in their config are treated on Linux.
- [ ] **Make shortcut display formatting platform-aware**
  - File: `crates/creso-ui/src/actions/bindings.rs` (`format_shortcut_display`)
  - It always renders macOS symbols (`⌃⌥⇧⌘`) and maps `secondary`/`super`/`win` to `⌘`. Render `Ctrl+Shift+P` / `Alt+↑` on Linux.
- [ ] **Replace hardcoded `⌘` / `⌥` strings in UI copy & tooltips**
  - Files:
    - `crates/creso-ui/src/onboarding.rs`
    - `crates/creso-ui/src/workspace/render.rs`
    - `crates/creso-ui/src/workspace/sidebar/view.rs`
    - `crates/creso-ui/src/workspace/sidebar/clipboard.rs`
    - `crates/creso-ui/src/workspace/documents.rs`
    - `crates/creso-ui/src/projects_panel.rs`
    - `crates/creso-ui/src/search_panel.rs`
    - `crates/creso-ui/src/git_panel.rs`
    - `crates/creso-ui/src/modals/quick_open.rs`
    - `crates/creso-ui/src/settings_modal/{appearance,editor,files,sidebar}.rs`
    - `crates/creso-ui/src/agent_panel/{dock,view,conversation/composer,conversation/timeline}.rs`
  - Also replace the macOS-only fallback hint `"Uses macOS Keychain sign-in"` in `crates/creso-ui/src/agent_panel/settings_view.rs` with platform-neutral or per-platform wording.
  - Follow the pattern in `crates/creso-ui/src/editor_urls.rs` (`open_link_shortcut_label`), or build the labels from `SHORTCUT_SPECS` with `format_shortcut_display`.

### Window Chrome & Application Menu
- [ ] **Remove the macOS traffic-light inset on Linux & add window controls**
  - Files:
    - `crates/creso-ui/src/window_chrome.rs` (`TRAFFIC_LIGHT_INSET` = 76 px, `traffic_light_drag_spacer`, `left_panel_drag_strip`)
    - `crates/creso-ui/src/workspace/render/layout.rs` (`reserve_editor_traffic_lights`)
    - `crates/creso-ui/src/split_view.rs`, `crates/creso-ui/src/split_view/pane.rs`
    - `crates/creso-ui/src/agent_panel/{surface,view}.rs` (fullscreen top bar)
    - `crates/creso-ui/src/agent_panel/dock.rs`, `crates/creso-ui/src/workspace/sidebar/view.rs` (left drag strip)
    - `crates/creso-ui/src/app_state.rs` (`resolve_window_options`, which uses `TitleBar::window_options()`)
  - Do not reserve the traffic-light spacer on Linux.
  - Decide between server-side decorations (SSD) and client-side decorations (CSD) with minimize/maximize/close buttons under Wayland/X11, and test dragging and resizing on GNOME, KDE, and tiling WMs.
- [ ] **Provide an in-window menu for Linux**
  - File: `crates/creso-ui/src/menu.rs`
  - Linux desktops generally do not show a global menu from `cx.set_menus(...)`, and `cx.set_dock_menu(...)` and `app.on_reopen` (`crates/creso-ui/src/lib.rs`) are macOS concepts.
  - Add a compact in-window menu (a button or a strip), or make sure every menu action (Settings, file operations, view toggles, Report a Bug, New Window) is reachable from the UI and the Command Palette.

### OS Integration (Wayland & X11)
- [ ] **Clipboard support for files and images**
  - File: `crates/creso-ui/src/clipboard.rs`
  - On macOS, `read_clipboard` falls back to `NSPasteboard` for file URLs and images that GPUI misses. Other platforms have no fallback.
  - Test pasting copied files (`text/uri-list` from Nautilus/Dolphin/Thunar) and screenshots into the Explorer and the agent composer under Wayland and X11. Add a fallback only if `cx.read_from_clipboard()` drops them.
- [ ] **External terminal**
  - File: `crates/creso-ui/src/workspace/external_terminal.rs`
  - "Open in external terminal" returns an error on non-macOS ("only supported on macOS"). Add a Linux launcher (`$TERMINAL`, `x-terminal-emulator`, `gnome-terminal`, `konsole`, …) or hide the action.
- [ ] **File dialogs, URL opening, and file manager reveal**
  - Confirm that `cx.prompt_for_paths`, `cx.prompt_for_new_path`, `cx.open_url`, and `cx.reveal_path` work through XDG Desktop Portals (`xdg-desktop-portal`) and `xdg-open`.
- [ ] **Storage locations (XDG)**
  - Everything except speech models lives under `dirs::config_dir()`: logs and crash reports (`creso_core::logs_dir`), local file history (`app_support_dir().join("history")` in `crates/creso-ui/src/local_history/mod.rs`), and agent chat archives (`crates/creso-agents/src/chat_store.rs`). Consider `~/.local/state` or `~/.local/share` for logs, history, and chats so `~/.config/cresoedit` stays small. Decide before the first Linux release to avoid a later migration.
- [ ] **Audio playback & microphone input**
  - Test `rodio` (Piper TTS) and `cpal` (Whisper dictation) on PipeWire and PulseAudio.

---

## Phase 3: Add-ons, Packaging & Releases

Goal: Automated Linux builds, downloadable packages, and add-on store parity.

### Native Extensions & Signed Catalog
- [ ] **Ship native add-ons for more than one platform**
  - Files:
    - `crates/creso-extensions/src/addons/catalog.rs` (`release_zip_url`)
    - `crates/creso-extensions/src/addons.rs` (`AddonManifest::platform`, `compatible`)
    - `scripts/package-addon.py`, `scripts/package-{color-picker,image-editor,joplin-extension}.sh`
    - `scripts/publish-extensions.py`
    - `.github/workflows/extension-release.yml`
  - Native add-ons (`color-picker`, the `image-editor` image tool, and the `joplin` document provider) already carry a `platform` field: `package-addon.py` stamps the build host (for example `macos-aarch64`), and `AddonManifest::compatible` only accepts a package whose platform equals `{std::env::consts::OS}-{ARCH}` (`linux-x86_64`, `linux-aarch64`).
  - But `release_zip_url` and `package-addon.py` produce a single `{id}-{version}.zip` per version, and the catalog has one entry per version. Extend the archive name and the catalog schema so one version can ship `macos-aarch64`, `linux-x86_64`, and `linux-aarch64` packages side by side.
  - The release workflow builds every package on `macos-15`. Add `ubuntu-latest` (and optionally `ubuntu-24.04-arm`) jobs for the three native extensions.

### Linux Packaging & Distribution
- [ ] **Desktop integration assets**
  - The only app icon is `crates/creso-app/assets/CresoEdit.icns` (macOS). Add `cresoedit.desktop` (with `StartupWMClass`, MIME types, `Exec=cresoedit %F`), PNG/SVG icons generated from `assets/branding/` (not embedded in `crates/*/assets`), and AppStream metadata (`io.cresohq.CresoEdit.metainfo.xml`).
- [ ] **Package formats & release workflow**
  - macOS releases are built and signed locally (`scripts/bundle-macos.sh`, `scripts/prepare-macos-release.sh`, `scripts/macos-signing.sh`; see `docs/releasing.md`). `.github/workflows/release.yml` only publishes the Sparkle feed when a release is published, so there is no CI build workflow to extend.
  - Add a Linux build workflow (or script) for `x86_64-unknown-linux-gnu` (optionally `aarch64-unknown-linux-gnu`) on a conservative glibc baseline (for example Ubuntu 22.04).
  - Ship at least one universal format (AppImage and/or Flatpak) plus a `.deb` and a plain `.tar.gz`.
- [ ] **Linux update notifications (non-Sparkle)**
  - Sparkle is macOS-only, and on other platforms the app update toast slot in `crates/creso-ui/src/workspace/toasts.rs` is always empty. On Linux, rely on package managers (Flatpak/APT/AUR), or add a GitHub Releases version check that shows a toast (like the existing CLI update toast) without replacing the binary.

---

## Verification Matrix (Before Shipping Linux v1)

- [ ] **Display servers:** Wayland (GNOME, KDE Plasma) and X11, including fractional scaling (125%, 150%, 200%) and multi-monitor restore.
- [ ] **Core editor:** Syntax highlighting, Tree-sitter WASM language add-on download and activation, Quick Open, project search, Git panel and blame, embedded PTY terminal, local history restore.
- [ ] **Clipboard & DnD:** Text copy/paste, image paste into the agent composer, file drag-and-drop from the file manager.
- [ ] **Native extensions:** Install and run `color-picker`, `image-editor`, and `joplin` from the signed catalog.
- [ ] **Speech:** Model download, offline Whisper dictation (PipeWire/PulseAudio microphone), and Piper TTS playback.
- [ ] **Agents:** CLI detection, install/update/login, ACP and Codex sessions.
- [ ] **Remote Companion:** Local HTTP/WebSocket server, QR pairing, and browser access.
