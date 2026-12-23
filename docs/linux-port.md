# CresoEdit on Linux

Status: **Released.** Linux packages (AppImage, `.deb`, `.tar.gz`, each for x86_64 and aarch64) ship with every release since 2.2.0. They are built by a script and a workflow; see [Releasing](releasing.md#linux-packages). The workspace builds, passes its tests, and runs under Wayland and X11.

Last checked against the code: **2026-12-08** (issue [#143](https://github.com/cresohq/cresoedit/issues/143)).

Platform code is chosen at compile time. Most of it uses `cfg!(target_os = "macos")` instead of `#[cfg]`, so both branches are type-checked on either system. Nothing below changes how CresoEdit behaves on macOS.

## What is different on Linux

| Area | Linux | Where |
| --- | --- | --- |
| Build | `whisper-rs` uses the CPU backend (Metal is macOS only), compiled with portable CPU flags (`GGML_NATIVE=OFF`, x86-64-v3 without AVX-512 / AVX-VNNI on x86_64 and baseline ARMv8-A on aarch64) so packaged builds do not emit build-host-only instructions. | `crates/creso-speech/Cargo.toml`, `.cargo/config.toml` |
| Fonts | The monospace fallback chain includes DejaVu Sans Mono, Ubuntu Mono, Liberation Mono, Noto Sans Mono, and `monospace`. | `crates/creso-core/src/font.rs` |
| Shortcuts | Defaults are written with `secondary-`. The **shortcut style** setting (`shortcut_style` in `config.toml`, asked for in the onboarding) maps it to Ctrl (`linux`, the default) or to Super (`macos`). Labels read `Ctrl+Shift+P` and are rebuilt when the bindings change. The terminal copies and pastes with Ctrl+Shift+C / Ctrl+Shift+V. | `crates/creso-ui/src/actions/style.rs`, `actions/keymap.rs`, `onboarding/shortcut_style.rs`, `settings_modal/keybindings/style_row.rs` |
| Window | Client-side decorations without a title bar: the bar in the top-left corner (tabs, sidebar, agent dock, diff header) starts with a menu button for the app menus, the one in the top-right corner ends with the window buttons. Under server-side decorations and in windows a tiling window manager laid out, only the menu button is drawn. Closing the last window quits the app. | `crates/creso-ui/src/window_frame.rs`, `window_chrome.rs`, `menu.rs` (`compact_app_menu`) |
| Launching | `cresoedit <paths>` opens files and folders. A second start hands its paths to the running instance over a Unix socket in `$XDG_RUNTIME_DIR/cresoedit` and exits, together with the launcher's `XDG_ACTIVATION_TOKEN` (Wayland) or `DESKTOP_STARTUP_ID` (X11), which the running instance uses to bring its window to the front (the desktop entry sets `StartupNotify=true` so launchers create them; this needs a patch to GPUI's Linux backend, see `vendor/README.md`). A development build uses `…/cresoedit/dev`, so it starts next to an installed CresoEdit. A folder opens in a window that has neither a project nor tabs, otherwise in a new window. A text file that does not exist yet, in a folder that does, opens as an empty tab and is created by the first save; any other path that does not exist opens nothing and is named in the status bar. | `crates/creso-core/src/launch.rs`, `launch/instance.rs`, `crates/creso-ui/src/launch.rs`, `launch/plan.rs` |
| Clipboard | Files copied in a file manager (`text/uri-list`, `x-special/gnome-copied-files`) arrive as paths, next to text and images. Files copied in the Explorer are offered in the same two formats next to their paths as text, so file managers paste them as files. This needs a patch to GPUI's Linux backend, because the selection belongs to its connection to the display server. | `vendor/gpui-fast-linux` (see `vendor/README.md`) |
| External terminal | "Open in external terminal" tries `$TERMINAL`, then `xdg-terminal-exec` / `x-terminal-emulator`, the terminal of the running desktop, and the other known terminal emulators. | `crates/creso-ui/src/workspace/external_terminal/linux.rs` |
| File manager | "Reveal in Finder" is "Show in File Manager". File dialogs, opening URLs, and revealing files go through GPUI (XDG Desktop Portal, `xdg-open`). | `crates/creso-ui/src/workspace/sidebar/context_menu.rs` |
| Data | Config in `$XDG_CONFIG_HOME/cresoedit`: settings and what goes with them (projects, agent profiles, themes, icon packs, languages, extensions). Data in `$XDG_DATA_HOME/cresoedit`: local history, chats, unsaved buffers, speech models, and installed add-ons (`addons/`). State in `$XDG_STATE_HOME/cresoedit`: logs and crash reports, the window session (`session.toml`), the Pilot store (`pilot/`, with its worktrees), paired Remote Companion devices (`remote-devices.json`), and the update check stamp. Sockets in `$XDG_RUNTIME_DIR/cresoedit`. Versions up to 2.8.1 kept the session, the Pilot store, paired devices, and add-ons in `$XDG_CONFIG_HOME/cresoedit`; the first start moves them (rename, or copy and then remove across file systems; nothing is overwritten) and points Git at moved Pilot worktrees. | `crates/creso-core/src/paths.rs`, `paths/relocate.rs` |
| Updates | A background check of the latest GitHub release, at most once a day and never at startup (**Check for updates automatically**, on by default). AppImage and `.tar.gz` installs download the package, verify its SHA-256, replace themselves, and offer a restart. A `.deb` install downloads the package and opens it with the system's installer or shows the `apt` command. A distribution package writes `system` into the `package-kind` marker (the AUR template does): it is checked like the others, but an update only shows "Update it with your package manager." with a link to the release notes, with no download, file replacement, or restart. Builds without a marker (`cargo build`) are never checked automatically; a manual check points to the release page. Sparkle stays macOS only. | `crates/creso-update` (`install.rs`), `crates/creso-ui/src/updater.rs`, `updater/linux.rs`, `updater/toast.rs`, `packaging/aur/PKGBUILD` |
| Packages | Desktop entry, icons rendered from `assets/branding/`, AppStream metadata, and one script for the three package formats. | `packaging/linux/`, `scripts/package-linux.sh`, `.github/workflows/linux-packages.yml` |
| Checks | `./scripts/check.sh` runs on Linux. The render-count check compares with `crates/creso-ui/perf-baseline-linux.json`. CI runs the lint and test stages on `ubuntu-latest`. | `.github/workflows/ci.yml`, `scripts/perf-check.sh` |

## Mac keyboards and the macOS shortcut style

With the macOS shortcut style, Super stands for Cmd. Two things get in the way on a Mac keyboard:

- **Cmd and Option swapped.** Keyboards with a Mac and a Windows mode (seen with a Logitech multi-device keyboard) send `KEY_LEFTALT` for the key labeled Cmd and `KEY_LEFTMETA` for Option in Windows mode (`libinput debug-events`), so no Cmd shortcut works. Switch the keyboard to its macOS mode, or swap Alt and Super: KDE Plasma under System Settings → Keyboard → Key Bindings → "Alt and Win behavior" → "Alt is swapped with Win", GNOME under Tweaks → Keyboard → Additional Layout Options, anywhere else with the XKB option `altwin:swap_alt_win`.
- **Desktop shortcuts on Super.** KDE Plasma 6 binds many Super combinations globally (`Super+I` System Settings, `Super+P` display OSD, `Super+E` Dolphin, `Super+L` lock, `Super+V` clipboard, `Super++/-` zoom, `Super+W/D/G/T/Q/A`, `Super+1…9`, `Super+arrows`, `Super+.` emoji, `Super+R` recording). They never reach CresoEdit unless they are moved in the desktop settings or **Capture desktop shortcuts** is on.

**Capture desktop shortcuts** (`capture_desktop_shortcuts` in `config.toml`, off by default) is shown under the Shortcut style row with the macOS style, next to a hint that sums up the above (also shown in the onboarding's shortcut step). It uses the Wayland protocol `zwp_keyboard_shortcuts_inhibit_manager_v1`: a window that gains keyboard focus requests an inhibitor, and the compositor applies it only while that window has the focus, so the desktop's shortcuts work again in any other window. The inhibitor is destroyed when the window closes, when the setting is turned off, or when the style changes to Linux. It is kept across focus changes because GNOME's permission prompt takes the focus, and destroying the inhibitor then would cancel the prompt. While it is active the compositor sends every key combination to CresoEdit, `Super+Tab` included; clicking another window gives the shortcuts back (GNOME also has `Super+Esc`). X11 has no equivalent short of grabbing the whole keyboard, so the row is disabled there with a note, and on compositors without the protocol with another one. The protocol needs a patch to GPUI's Linux backend (`vendor/gpui-fast-linux`, see `vendor/README.md`); the app side is `crates/creso-ui/src/desktop_shortcuts.rs` and `settings_modal/keybindings/capture_row.rs`.

## Known limits

- **Native extensions** (Color Picker, Image Editor, PDF Viewer, Joplin) ship packages for `linux-x86_64` and `linux-aarch64` next to the macOS one in the same catalog version (see [extensions/README.md](../extensions/README.md#platform-packages)). A version published before its Linux packages shows "Not available on this platform." in the Extensions view instead of an Install button. The Color Picker is not bundled with the Linux packages; install it from the store.
- **Dictation** uses a local Whisper model, as on every platform. Whisper runs on the CPU; GPU backends are not enabled.
- **Packages** exist as AppImage, `.deb`, and `.tar.gz`. There is no Flatpak, Snap, rpm, or APT repository, and the packages are not signed. The AUR package `cresoedit-bin` is not published yet: its template `packaging/aur/PKGBUILD` is unpublished and holds placeholders that `scripts/aur-pkgbuild.py` fills for a release (see [releasing.md](releasing.md#update-the-aur-package)).
- The packages are built on Ubuntu 24.04 and need glibc 2.39. The Linux packages of native extensions are built on Ubuntu 24.04 too (`.github/workflows/extension-release.yml`), so they never need a newer glibc than the app; `scripts/test-workflows.py` keeps both runner lists in step.

## Verification

Verified on EndeavourOS (Arch) with KDE Plasma 6, in nested KWin sessions under Wayland and under X11 (Xwayland), driven with synthetic input and screenshots. Since 2026-12-06 the steps below ran against the packages themselves: the AppImage under Wayland and the unpacked `.tar.gz` under X11.

| Area | State | Notes |
| --- | --- | --- |
| Build, Clippy, tests, docs | Verified (x86_64) | `./scripts/check.sh`. aarch64 is not built locally; the packages workflow covers it. |
| Package script | Verified (x86_64) | All three packages built with `--out` under `target/`. Checksums, `.deb` control data and `md5sums`, the layout, `package-kind`, bundled libraries, license files, `desktop-file-validate`, and `appstreamcli validate` checked. The `.deb` was unpacked, not installed (no `apt` on the test machine). |
| Start under Wayland and X11 | Verified | No system title bar, `WM_CLASS` / app id `cresoedit` (matches the desktop entry). |
| Onboarding | Verified | All six steps; the shortcut step with arrow keys and click. |
| Title bar | Verified | Drag, double-click to maximize and restore, the maximize, minimize and close buttons, resizing from a corner. The buttons follow the desktop's button layout (GNOME's default shows only Close). |
| Window menu | Verified | All submenus, Settings, Check for Updates, Quit. |
| Editor shortcuts (Ctrl style) | Verified | `Ctrl+S`, `Ctrl+Z`, `Ctrl+Shift+Z`, `Ctrl+Y`, `Ctrl+A/C/X/V`, `Ctrl+F`, `Ctrl+T`, `Ctrl+,`, `Ctrl+B`, `Ctrl+J`, `Ctrl+Q`, each checked against the file on disk or a screenshot. |
| Switching the shortcut style while the app runs | Verified (X11) | `Ctrl+Z` in a text field still undoes after the switch to Super. |
| Capture desktop shortcuts | Not verified | Inhibit rules unit-tested (`shortcuts_inhibit_state` in `vendor/gpui-fast-linux`); `Super+I/P/L/V/E` on KDE Plasma 6 under Wayland still to try. |
| Integrated terminal | Verified | Runs commands, `Ctrl+C` interrupts, mouse selection with `Ctrl+Shift+C`, `Ctrl+Shift+V`. |
| `cresoedit <dir>` / `<files>`, second instance | Verified | Files open as tabs in the running window; the second process exits with 0 and brings a minimized window back. A folder leaves a window with loose tabs alone; a missing path is named in the status bar. |
| Close through the title bar, quit, session restore | Verified | The next start restores the project and its tabs. |
| Pasting copied files into the Explorer | Verified (Wayland and X11) | Qt (`text/uri-list` only) and GNOME formats, names with spaces and umlauts. |
| Pasting files copied in the Explorer into a file manager | Not verified by hand yet | Formats unit-tested (`file_list` tests in `vendor/gpui-fast-linux`); paste in Dolphin and Files under Wayland and X11 still to try. |
| Pasting a copied image into the Explorer | Verified with the debug build | |
| External terminal, Show in File Manager, Open Folder dialog | Verified (KDE) | Konsole opens in the project folder, Dolphin selects the file, the portal's folder dialog opens. |
| Manual update check | Verified in all three package kinds | "You are up to date" toast and Settings status against the real release list. |
| Update download and install (AppImage, `.tar.gz`, `.deb`) | Unit tests only | Releases with Linux packages exist since 2.2.0; updating an installed package to a newer release is still to try in each package kind. |
| Package-manager notice (`system` marker) | Verified with the debug build | A build reporting an older version next to a `system` marker shows the notice on the automatic and the manual check and downloads nothing. Installing with `makepkg -si` from `packaging/aur/PKGBUILD` (filled by `scripts/aur-pkgbuild.py`) is still to try. |
| Speech settings, model downloads | Verified | A Whisper modeldownloads into `$XDG_DATA_HOME/cresoedit`. |
| Dictation | Not verified | Needs a microphone. Uses ALSA's default device, which PipeWire (`pipewire-alsa`) and PulseAudio provide. |
| Linux Packages workflow | Verified | Built the x86_64 and aarch64 packages of 2.2.0 and 2.3.0; the App Release workflow calls it for a release tag and attaches the attested packages to the draft (`docs/releasing.md`). |
| Running the aarch64 packages, installing the `.deb` | Not run | |
| Pasting into the agent composer | Not verified | Uses the same clipboard path as the Explorer. |
| IME, fractional scaling, multi-monitor, GNOME, tiling window managers | Not verified | |
| Agents, Remote Companion, Git panel | Not verified beyond the test suite | No Linux-specific code besides shortcuts. |
