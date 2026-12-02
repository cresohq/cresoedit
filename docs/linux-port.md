# Linux Port Roadmap

Status: **Planned (not started)**

CresoEdit's architecture is already well-prepared for Linux: all library crates (`creso-core`, `creso-projects`, `creso-git`, `creso-terminal`, `creso-agents`, `creso-extensions`, `creso-remote`, `creso-app`) and the bundled extensions (`color-picker`, `image-editor`, `joplin`) are platform-independent Rust, `gpui-kit` (`0.11`) natively supports Linux (Wayland + X11, Vulkan/Blade, `font-kit`), and macOS-specific subsystems (`updater`, `objc2-*` pasteboard helpers) are already gated behind `#[cfg(target_os = "macos")]`.

This document tracks every task needed to bring CresoEdit to first-class Linux support, ordered in three milestones.

---

## Already Linux-Ready

- **UI runtime:** `gpui-kit` enables `wayland` and `x11` out of the box.
- **Storage paths:** All crates use `dirs::config_dir()` / `dirs::data_dir()`, mapping cleanly to XDG paths (`~/.config/cresoedit`, `~/.local/share/cresoedit`).
- **Terminal & Agents:** `creso-terminal` already handles non-macOS Unix shells (`crates/creso-terminal/src/session.rs`), and `creso-agents` already maps `linux_amd64` / `linux_arm64` CLI binaries (`crates/creso-agents/src/cli_manager.rs`).
- **Language Add-ons:** Tree-sitter language packs are distributed as WebAssembly modules and work cross-platform.
- **Speech Capture:** `gpui-component`'s `speech` feature captures microphone audio via `cpal` on Linux, and CresoEdit provides its own offline `WhisperRecognizer` (`crates/creso-ui/src/whisper_recognizer.rs`) instead of relying solely on OS dictation.
- **Sparkle Updater:** Already compiled out on non-macOS targets (`crates/creso-ui/src/lib.rs`, `app_state.rs`, `menu.rs`, `settings_modal/application.rs`, `workspace/render.rs`, `workspace.rs`).

---

## Phase 1: Compiling & Running on Linux

Goal: `cargo build --workspace` and `cargo test --workspace` succeed on Linux (x86_64 & aarch64), and the app launches cleanly under Wayland and X11.

- [ ] **Gate `whisper-rs` Metal feature to macOS**
  - File: `crates/creso-speech/Cargo.toml`
  - Currently `whisper-rs` enables `features = ["metal"]` unconditionally, which fails to build on Linux.
  - Move the `metal` feature under `[target.'cfg(target_os = "macos")'.dependencies]`.
  - Use CPU default on Linux initially; evaluate optional `vulkan` or `openblas` features for faster local transcription later.
  - Note: `crates/creso-speech/build.rs` already returns early when `CARGO_CFG_TARGET_OS != "macos"`.
- [ ] **Verify `piper-rs` (`ort` + `espeak-rs`) linking on Linux**
  - File: `crates/creso-speech/Cargo.toml`
  - Confirm ONNX Runtime (`ort`) and `espeak-rs` build and link cleanly on standard Linux toolchains (Ubuntu/Debian/Fedora/Arch) without broken runtime shared-library paths.
- [ ] **Fix Linux monospace font fallbacks**
  - File: `crates/creso-core/src/font.rs`
  - `SYSTEM` currently defaults to `".SystemUIFont"` (macOS-only) and `FALLBACKS` omits common Linux monospace fonts.
  - Add Linux-friendly fallbacks (`DejaVu Sans Mono`, `Ubuntu Mono`, `Liberation Mono`, `Noto Sans Mono`, `monospace`) and use a non-macOS system fallback on Linux.
- [ ] **Document Linux system build dependencies**
  - Add a Linux build section to `README.md` listing required system packages (e.g., `libasound2-dev`, `libwayland-dev`, `libxkbcommon-dev`, `libxcb1-dev`, `libvulkan-dev`, `libfontconfig1-dev`, `cmake`, `clang`, `pkg-config`).
- [ ] **Add a Linux CI job**
  - File: `.github/workflows/ci.yml`
  - Add an `ubuntu-latest` job running `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo test --locked --workspace` (matching the existing `macos-15` jobs) so Linux regressions are caught on every PR.

---

## Phase 2: Native Linux Desktop UX

Goal: CresoEdit feels native on Linux desktops (GNOME, KDE, tiling WMs) rather than like a macOS port.

### Keybindings & Shortcut Display
- [ ] **Switch default shortcuts from `cmd-*` to `secondary-*`**
  - File: `crates/creso-ui/src/actions.rs`
  - Replace hardcoded `"cmd-..."` defaults in `SHORTCUT_SPECS`, the `"cmd-p"` quick-open alias, and `fixed_key_bindings()` with GPUI's platform-aware `"secondary-..."` (Cmd on macOS, Ctrl on Linux) where appropriate.
  - Review macOS-only bindings (`cmd-q`, `cmd-m`, `ctrl-cmd-f`, `shift-cmd-left/right`, `cmd-alt-left/right`) and define idiomatic Linux equivalents (e.g., `F11` for fullscreen, `ctrl-q` for quit, `home`/`end` & `ctrl-left/right` word navigation, `ctrl-pagedown`/`ctrl-pageup` for tab cycling).
  - Verify `ctrl-v` / `ctrl-shift-v` / `ctrl-c` handling in the terminal panel and agent composer (`crates/creso-ui/src/agent_panel/input.rs`, `crates/creso-ui/src/terminal_panel.rs`) so terminal SIGINT (`Ctrl+C`) and clipboard copy/paste do not conflict.
- [ ] **Make shortcut display formatting platform-aware**
  - File: `crates/creso-ui/src/actions.rs` (`format_shortcut_display`)
  - Render `Ctrl+Shift+P` / `Alt+↑` on Linux instead of macOS symbols (`⌘⇧P`, `⌥↑`).
- [ ] **Replace hardcoded `⌘` / `⌥` strings in UI copy & tooltips**
  - Files:
    - `crates/creso-ui/src/onboarding.rs`
    - `crates/creso-ui/src/workspace/render.rs`
    - `crates/creso-ui/src/projects_panel.rs`
    - `crates/creso-ui/src/sidebar.rs`
    - `crates/creso-ui/src/search_panel.rs`
    - `crates/creso-ui/src/git_panel.rs`
    - `crates/creso-ui/src/modals.rs`
    - `crates/creso-ui/src/settings_modal/{appearance,editor,files,sidebar}.rs`
    - `crates/creso-ui/src/agent_panel/{dock,view,conversation/composer,conversation/timeline}.rs`
    - `crates/creso-ui/src/workspace/sidebar/clipboard.rs`
    - `crates/creso-ui/src/workspace/documents.rs`
  - Follow the pattern already established in `crates/creso-ui/src/editor_urls.rs` (`open_link_shortcut_label`) or format labels dynamically from `SHORTCUT_SPECS` via `format_shortcut_display`.

### Window Chrome & Application Menu
- [ ] **Remove macOS traffic-light inset on Linux & add Linux window controls**
  - Files:
    - `crates/creso-ui/src/window_chrome.rs` (`TRAFFIC_LIGHT_INSET`, `traffic_light_drag_spacer`, `left_panel_drag_strip`)
    - `crates/creso-ui/src/split_view/pane.rs`
    - `crates/creso-ui/src/agent_panel/{dock,view}.rs`
    - `crates/creso-ui/src/sidebar.rs`
    - `crates/creso-ui/src/app_state.rs` (`resolve_window_options`)
  - Do not reserve the 76px left traffic-light spacer on Linux.
  - Decide between server-side decorations (SSD) or client-side decorations (CSD) with minimize/maximize/close buttons on the right under Wayland/X11, and test window dragging/resizing on GNOME, KDE, and tiling WMs.
- [ ] **Provide an in-window menu for Linux**
  - File: `crates/creso-ui/src/menu.rs`
  - Linux desktops generally do not display a global macOS-style menu bar via `cx.set_menus(...)` / `cx.set_dock_menu(...)`.
  - Add a compact in-window menu button (hamburger or top menu strip) or ensure every menu action (Settings, File operations, View toggles, Report a Bug, New Window) is easily discoverable from the UI and Command Palette.

### OS Integration (Wayland & X11)
- [ ] **Verify clipboard support for files and images**
  - File: `crates/creso-ui/src/clipboard.rs`
  - Test pasting copied files (`text/uri-list` from Nautilus/Dolphin/Thunar) and screenshots/images into the Explorer and Agent Composer under both Wayland and X11.
  - Add Linux-specific fallback handling if GPUI's `cx.read_from_clipboard()` drops file URIs or prioritizes text over image data.
- [ ] **Verify file dialogs, URL opening, and file manager reveal**
  - Confirm `cx.prompt_for_paths`, `cx.prompt_for_new_path`, `cx.open_url`, and `cx.reveal_path` work reliably via XDG Desktop Portals (`xdg-desktop-portal`) and `xdg-open`.
- [ ] **Verify audio playback & microphone input**
  - Test `rodio` (Piper TTS playback) and `cpal` (Whisper dictation capture) on PipeWire and PulseAudio systems.

---

## Phase 3: Add-ons, Packaging & Releases

Goal: Automated Linux builds, downloadable packages, and full add-on store parity.

### Native Extensions & Signed Catalog
- [ ] **Support multi-platform native add-ons in the catalog and download URLs**
  - Files:
    - `crates/creso-extensions/src/addons/catalog.rs` (`release_zip_url`)
    - `scripts/package-addon.py`
    - `scripts/publish-extensions.py`
    - `.github/workflows/extension-release.yml`
  - Currently `release_zip_url` and `package-addon.py` produce a single `{id}-{version}.zip` per version, without `{platform}` in the archive filename.
  - Extend the archive naming/catalog schema so a single native add-on version (`color-picker`, `image-editor`, `joplin`) can ship `macos-aarch64`, `linux-x86_64`, and `linux-aarch64` packages side by side.
  - Add `ubuntu-latest` (and optionally `ubuntu-24.04-arm`) jobs in `.github/workflows/extension-release.yml` to build and publish Linux binaries for the three native extensions.

### Linux Packaging & Distribution
- [ ] **Desktop integration assets**
  - Add `cresoedit.desktop` (with `StartupWMClass`, MIME types, and `Exec=cresoedit %F`), high-res PNG/SVG application icons, and an AppStream metadata file (`io.cresohq.CresoEdit.metainfo.xml`).
- [ ] **Package formats & release workflow**
  - File: `.github/workflows/release.yml`
  - Build release binaries for `x86_64-unknown-linux-gnu` (and optionally `aarch64-unknown-linux-gnu`) on a conservative glibc baseline (e.g., Ubuntu 22.04 LTS) for broad distro compatibility.
  - Ship at least one universal format (e.g., **AppImage** and/or **Flatpak**) plus a **`.deb`** package and plain `.tar.gz` archive.
- [ ] **Linux update notifications (non-Sparkle)**
  - Sparkle is macOS-only. On Linux, either rely on package managers (Flatpak/APT/AUR) or add a lightweight GitHub Releases version check (similar to the existing CLI update toast) that notifies users when a newer release is available without self-modifying binaries.

---

## Verification Matrix (Before Shipping Linux v1)

- [ ] **Display servers:** Wayland (GNOME, KDE Plasma) and X11, including fractional scaling (125%, 150%, 200%) and multi-monitor restore.
- [ ] **Core editor:** Syntax highlighting, Tree-sitter WASM language add-on download & activation, quick open, project search, Git panel & blame, embedded PTY terminal.
- [ ] **Clipboard & DnD:** Text copy/paste, image paste into agent composer, file drag-and-drop from native file manager.
- [ ] **Native extensions:** Install and run `color-picker`, `image-editor`, and `joplin` from the signed catalog.
- [ ] **Speech:** Offline Whisper dictation (microphone via PipeWire/PulseAudio) and Piper TTS playback.
- [ ] **Remote Companion:** Local HTTP/WebSocket server, QR pairing, and browser access.
