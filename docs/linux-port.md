# CresoEdit on Linux

Status: **Implemented, not released yet.** The workspace builds, passes its tests, and runs under Wayland and X11. Packages (AppImage, `.deb`, `.tar.gz`) are built by a script and a workflow but have not been published; see [Releasing](releasing.md#linux-packages).

Last checked against the code: **2026-12-06** (issue [#84](https://github.com/cresohq/cresoedit/issues/84)).

Platform code is chosen at compile time. Most of it uses `cfg!(target_os = "macos")` instead of `#[cfg]`, so both branches are type-checked on either system. Nothing below changes how CresoEdit behaves on macOS.

## What is different on Linux

| Area | Linux | Where |
| --- | --- | --- |
| Build | `whisper-rs` uses the CPU backend (Metal is macOS only). espeak-ng is built without `sonic` and `pcaudio`, so it does not depend on which system libraries are installed. ONNX Runtime is linked statically. | `crates/creso-speech/Cargo.toml`, `.cargo/config.toml`, `scripts/cmake/linux-bundled-deps.cmake` |
| Fonts | The monospace fallback chain includes DejaVu Sans Mono, Ubuntu Mono, Liberation Mono, Noto Sans Mono, and `monospace`. | `crates/creso-core/src/font.rs` |
| Shortcuts | Defaults are written with `secondary-`. The **shortcut style** setting (`shortcut_style` in `config.toml`, asked for in the onboarding) maps it to Ctrl (`linux`, the default) or to Super (`macos`). Labels read `Ctrl+Shift+P` and are rebuilt when the bindings change. The terminal copies and pastes with Ctrl+Shift+C / Ctrl+Shift+V. | `crates/creso-ui/src/actions/style.rs`, `actions/keymap.rs`, `onboarding/shortcut_style.rs`, `settings_modal/keybindings/style_row.rs` |
| Window | Client-side decorations with CresoEdit's own title bar: a menu button for the app menus, the window title, and the window buttons. Where the desktop insists on server-side decorations, the bar only keeps the menu button. Closing the last window quits the app. | `crates/creso-ui/src/title_bar.rs`, `window_chrome.rs`, `menu.rs` (`compact_app_menu`) |
| Launching | `cresoedit <paths>` opens files and folders. A second start hands its paths to the running instance over a Unix socket in `$XDG_RUNTIME_DIR/cresoedit` and exits. A development build uses `…/cresoedit/dev`, so it starts next to an installed CresoEdit. A folder opens in a window that has neither a project nor tabs, otherwise in a new window. A path that does not exist opens nothing and is named in the status bar. | `crates/creso-core/src/launch.rs`, `launch/instance.rs`, `crates/creso-ui/src/launch.rs`, `launch/plan.rs` |
| Clipboard | Files copied in a file manager (`text/uri-list`, `x-special/gnome-copied-files`) arrive as paths, next to text and images. This needs a patch to GPUI's Linux backend, because the selection belongs to its connection to the display server. | `vendor/gpui-fast-linux` (see `vendor/README.md`) |
| External terminal | "Open in external terminal" tries `$TERMINAL`, then `xdg-terminal-exec` / `x-terminal-emulator`, the terminal of the running desktop, and the other known terminal emulators. | `crates/creso-ui/src/workspace/external_terminal/linux.rs` |
| File manager | "Reveal in Finder" is "Show in File Manager". File dialogs, opening URLs, and revealing files go through GPUI (XDG Desktop Portal, `xdg-open`). | `crates/creso-ui/src/workspace/sidebar/context_menu.rs` |
| Data | Config in `$XDG_CONFIG_HOME/cresoedit`, data (history, chats, models) in `$XDG_DATA_HOME/cresoedit`, logs and session state in `$XDG_STATE_HOME/cresoedit`, sockets in `$XDG_RUNTIME_DIR/cresoedit`. | `crates/creso-core/src/paths.rs` |
| Updates | A background check of the latest GitHub release, at most once a day and never at startup (**Check for updates automatically**, on by default). AppImage and `.tar.gz` installs download the package, verify its SHA-256, replace themselves, and offer a restart. A `.deb` install downloads the package and opens it with the system's installer or shows the `apt` command. Builds that no package installed (`cargo build`, distribution packages) are never checked automatically; a manual check points to the release page. Sparkle stays macOS only. | `crates/creso-update`, `crates/creso-ui/src/updater.rs`, `updater/linux.rs`, `updater/toast.rs` |
| Packages | Desktop entry, icons rendered from `assets/branding/`, AppStream metadata, and one script for the three package formats. | `packaging/linux/`, `scripts/package-linux.sh`, `.github/workflows/linux-packages.yml` |
| Checks | `./scripts/check.sh` runs on Linux. The render-count check compares with `crates/creso-ui/perf-baseline-linux.json`. CI runs the lint and test stages on `ubuntu-latest`. | `.github/workflows/ci.yml`, `scripts/perf-check.sh` |

## Known limits

- **Native extensions** (Color Picker, Image Editor, PDF Viewer, Joplin) are built for macOS only. Installing one on Linux reports that it was built for another platform. Tracked in [#85](https://github.com/cresohq/cresoedit/issues/85). Language add-ons (WebAssembly) work.
- **Copying files out of the Explorer** puts their paths on the clipboard as text. Pasting them into a file manager as files is not supported.
- **Whisper** runs on the CPU. GPU backends are not enabled.
- **Packages** exist as AppImage, `.deb`, and `.tar.gz`. There is no Flatpak, Snap, rpm, AUR package, or APT repository, and the packages are not signed.
- The aarch64 packages are built on Ubuntu 24.04 and need glibc 2.39. The x86_64 packages need glibc 2.35.

## Verification

Verified on EndeavourOS (Arch) with KDE Plasma 6, in nested KWin sessions under Wayland and under X11 (Xwayland), driven with synthetic input and screenshots:

| Area | State | Notes |
| --- | --- | --- |
| Build, Clippy, tests, docs | Verified (x86_64) | `./scripts/check.sh`. aarch64 is not built locally; the packages workflow covers it. |
| Start under Wayland and X11 | Verified | Own title bar, `WM_CLASS` / app id `cresoedit`. |
| Onboarding shortcut style, labels, Settings | Verified | Arrow keys and click, labels in the menus, `Ctrl+,` opens Settings. |
| Window menu | Verified | All submenus, Settings, Check for Updates, Quit. |
| `cresoedit <dir>` / `<files>`, second instance | Verified | Files open as tabs in the running window; the second process exits with 0. |
| Close through the title bar, session restore | Verified | The next start restores the project. |
| Pasting copied files and screenshots into the Explorer | Verified (Wayland and X11) | Qt (`text/uri-list` only) and GNOME formats, names with spaces and umlauts, a copied image. |
| Manual update check | Verified | "You are up to date" toast and Settings status against the real release list. |
| Update download and install (AppImage, `.tar.gz`, `.deb`) | Unit tests only | Needs a published release with Linux packages. |
| Package script and workflow | Not run | Building packages needs the maintainer's go-ahead (`AGENTS.md` §6.1). |
| Pasting into the agent composer | Not verified | Uses the same clipboard path as the Explorer. |
| File dialogs, open URL, show in file manager | Not verified | Handled by GPUI through portals and `xdg-open`. |
| External terminal | Not verified in a session | The launcher selection is unit-tested. |
| Dictation and Piper voices | Not verified | Both use ALSA's default device, which PipeWire (`pipewire-alsa`) and PulseAudio provide. |
| GNOME, tiling window managers, fractional scaling, multi-monitor | Not verified | |
| Agents, Remote Companion, Git panel, terminal | Not verified beyond the test suite | No Linux-specific code besides shortcuts. |
