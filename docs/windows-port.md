# Windows Port Roadmap

Status: **Backlog (depends on [docs/linux-port.md](linux-port.md))**

Last checked against the code: **2026-12-05** (`main` at `dbdc679`).

This roadmap assumes the shared cross-platform work from [docs/linux-port.md](linux-port.md) is done first: `whisper-rs` feature gating, font fallbacks, `secondary-` keybindings, platform-aware shortcut display, removing the traffic-light inset and adding window controls, an in-window menu, an external-terminal launcher, multi-platform native add-on packages, and a non-Sparkle update notification.

Everything below covers only the **Windows-specific** work on top of that baseline.

## Cross-compile check

Not tried. Only the `aarch64-apple-darwin` target is installed for the pinned toolchain (`rust-toolchain.toml`, Rust 1.100.1), and adding targets is out of scope here. `x86_64-pc-windows-msvc` also needs the MSVC linker and Windows SDK for the C/C++ dependencies (`whisper.cpp`, `espeak-ng`, ONNX Runtime), so a useful check needs a Windows machine or CI runner (see Phase 1).

---

## Already Windows-Ready

- **UI runtime:** `gpui-kit` (`0.12`, `gpui-fast` runtime) supports Windows through `gpui-fast-windows` (Direct3D 11, DirectComposition, DirectWrite, Win32). `gpui-kit` enables `windows-manifest-provided-by-host` on `gpui-fast`, so GPUI embeds no manifest and the app must provide one (Phase 1). The `speech` feature adds WinRT `Media.SpeechRecognition` and `cpal` (WASAPI) microphone capture.
- **Storage paths:** `dirs::config_dir()` and `dirs::data_dir()` both map to `%APPDATA%` (Roaming) on Windows, so config, logs, local history, chats, and speech models all end up in `%APPDATA%\cresoedit` (see Phase 2).
- **Terminal PTY:** `portable-pty` 0.9 uses ConPTY. `resolve_shell` in `crates/creso-terminal/src/session.rs` uses `$SHELL` if set, otherwise `COMSPEC` / `cmd.exe` (`#[cfg(windows)]`); `configure_shell_args` adds no flags on non-Unix.
- **Native extension binaries:** In `crates/creso-extensions/src/host.rs`, `temporary_executable` appends `std::env::consts::EXE_SUFFIX` (`.exe`), local extension manifests get `.exe` added to an `executable` without an extension (`cfg!(windows)`), and the `PermissionsExt` checks are behind `#[cfg(unix)]`.
- **Unix-only permission helpers:** Permission bits are behind `#[cfg(unix)]` and skipped elsewhere in `creso-history` (`fsutil.rs`, `log.rs`), `creso-remote` (`auth.rs`), and `creso-agents` (`rewind.rs`, and `is_executable_file` in `cli_manager.rs`).
- **Case-insensitive search:** `crates/creso-projects/src/content_search/filters.rs` uses `case_insensitive(cfg!(any(target_os = "macos", windows)))` for path globs.
- **Drive letters in agent links:** `looks_like_filesystem_path` in `crates/creso-ui/src/agent_panel/conversation/markdown.rs` already avoids treating a lone drive letter as a path when stripping `:line` (see Phase 2 for the rest).

---

## Phase 1: Compiling & Running on Windows (MSVC)

- [ ] **Configure `creso-app` as a Windows GUI app with manifest & icon**
  - Files: `crates/creso-app/src/main.rs`, a new `crates/creso-app/build.rs`, a new Windows manifest and `.ico` asset (the only icon today is `crates/creso-app/assets/CresoEdit.icns`)
  - Add `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` so launching CresoEdit does not open a console window. Logging already goes to a daily rolling file in `creso_core::logs_dir()` as well as stderr.
  - Embed an application manifest (Per-Monitor V2 DPI awareness, UTF-8 active code page, common controls) and the `.ico` resource via `build.rs`. `gpui-fast` skips its own manifest because `gpui-kit` sets `windows-manifest-provided-by-host`, so there is no collision; `gpui-fast`'s `resources/windows/gpui.manifest.xml` can serve as a template.
- [ ] **Verify the `creso-speech` MSVC build (`whisper-rs` + `espeak-rs` + `ort`)**
  - File: `crates/creso-speech/Cargo.toml`
  - Verify that `whisper.cpp` (CPU backend once Metal is gated), `espeak-rs`, and `ort` 2.0.0-rc.12 (ONNX Runtime) compile and link with MSVC + CMake.
  - Decide whether `onnxruntime.dll` is bundled next to `cresoedit.exe` or linked statically.
- [ ] **Add Windows font fallbacks**
  - File: `crates/creso-core/src/font.rs`
  - `available_mono_fonts` already lists `Consolas` and `Cascadia Code` for the picker, but `resolve_mono_font` only falls back through the macOS-oriented `FALLBACKS` and then `.SystemUIFont`. Add `Cascadia Mono` / `Cascadia Code` / `Consolas` to the fallbacks and avoid `.SystemUIFont` on Windows.
- [ ] **Add a Windows CI job**
  - File: `.github/workflows/ci.yml`
  - Add a `windows-latest` build/clippy/test job. `scripts/check.sh` and its guards are Bash/Python, so either run them under Git Bash or call the `cargo` steps directly.
  - `#[cfg(unix)]` tests are skipped on Windows. Check whether they need Windows counterparts: `creso-agents` (`cli_manager/detection_tests.rs`, `rewind/tests.rs`; `hub/tests.rs`, `protocol/jsonrpc/tests.rs`, and `protocol/acp/session/tests.rs` spawn shell-script fake agents and most need Windows versions), `creso-git` (`tests/worktree_safety.rs`, symlinks), `creso-extensions` (`addons.rs`, `host.rs`, `image_api.rs`), `creso-projects` (`tree/import.rs`), `creso-core` (`formatter.rs`), and `creso-ui` (`agent_panel/linked_paths.rs`).
  - Many tests use Unix paths such as `/tmp/…` as plain strings (for example in `creso-ui` and `creso-agents`). Expect assertion failures where those paths are joined, normalized, or compared with `Path::is_absolute`.

---

## Phase 2: Windows Subprocesses, Paths & Shell Behavior

- [ ] **Suppress console windows for background subprocesses (`CREATE_NO_WINDOW`)**
  - Production files that spawn processes:
    - `crates/creso-git/src/client.rs` and `client/{status,blame,history,worktree}.rs` (`git`)
    - `crates/creso-projects/src/tree/index.rs`
    - `crates/creso-core/src/formatter.rs`
    - `crates/creso-extensions/src/{host,color_api,image_api}.rs`
    - `crates/creso-agents/src/cli_manager.rs` and `protocol/jsonrpc.rs` (CLI probes, install shell, ACP/Codex agent processes)
  - Add one shared helper (using `std::os::windows::process::CommandExt::creation_flags(0x0800_0000)`) so background `git`, formatter, extension, and agent commands never open a `conhost.exe` window.
- [ ] **Replace `/bin/sh` and Unix-only binary lookup in `creso-agents`**
  - Files: `crates/creso-agents/src/cli_manager.rs`, `cli_manager/update_command.rs`, `crates/creso-agents/src/model/provider.rs`
  - `spawn_streaming_shell_task` runs every install/update/login command through `Command::new("/bin/sh")`. Use PowerShell or `cmd.exe` on Windows.
  - The commands themselves are Unix shell: `curl … | sh`/`bash` installers (Antigravity, Codex, Cursor, OpenCode), `npm install -g --prefix "$HOME/.npm-global"` (Claude ACP adapter, Pi), `brew upgrade` (Codex), and single-quote escaping in `shell_quote`. Provide Windows commands (PowerShell installers where the vendors publish them, `npm` without the `$HOME` prefix, `winget`) or hide install/update when none exists.
  - `resolve_binary` / `is_executable_file`: on non-Unix every existing file counts as executable, and `ProviderId::binary_names()` has no extensions. Resolve `.exe`, `.cmd`, and `.bat` shims (npm installs `claude-agent-acp.cmd` and similar), and spawn `.cmd`/`.bat` files through `cmd /c`, because `Command::new` cannot run them directly.
  - `creso_core::search_path::enriched_path` only adds Unix directories (`~/.local/bin`, `/opt/homebrew/bin`, `/usr/local/bin`, …). Add `%APPDATA%\npm`, `%LOCALAPPDATA%\Programs`, `%USERPROFILE%\.cargo\bin`, and similar.
  - `infer_install_method` matches `/opt/homebrew/` and `/Cellar/` with forward slashes; add Windows install paths.
  - Extend `antigravity_manifest_platform()` if a Windows binary is published (it returns `None` for anything but macOS and Linux).
- [ ] **Formatter lookup on Windows**
  - File: `crates/creso-core/src/formatter.rs`
  - `run_formatter` spawns `rustfmt`, `gofmt`, `shfmt`, `ruff`, `clang-format`, `prettier`, and `biome` with `Command::new(tool)` and only adds Unix directories to `PATH` (`~/.cargo/bin`, `~/.local/bin`, `/opt/homebrew/bin`, `/usr/local/bin`, `/usr/local/go/bin`). Add Windows directories and run `.cmd` shims (an npm-installed `biome` or `prettier`; the project-local lookup already uses `node_modules/.bin/prettier.cmd`) through `cmd /c`.
- [ ] **Improve the default terminal shell on Windows**
  - File: `crates/creso-terminal/src/session.rs`
  - Prefer `pwsh.exe` or `powershell.exe` when available before falling back to `COMSPEC` / `cmd.exe`. Note that `$SHELL` wins first, which picks up Git Bash/MSYS shells when they export it.
- [ ] **Handle Windows drive letters & `file:///` URIs**
  - Files:
    - `crates/creso-ui/src/agent_panel/conversation/markdown.rs` (`parse_agent_file_link`: only `rest.starts_with('/')` / `file_part.starts_with('/')` are treated as absolute)
    - `crates/creso-remote/web/markdown.js`
    - `crates/creso-core/src/urls.rs`
  - Make sure `C:\path\to\file.rs:42` and `file:///C:/path/to/file.rs#L10-L20` parse, normalize, and open without losing the drive prefix or mixing up separators.
- [ ] **Storage locations**
  - Everything lands in Roaming `%APPDATA%\cresoedit`, including large or machine-specific data: speech and TTS models (`crates/creso-speech/src/download.rs`, `tts_download.rs`), logs, local file history, and agent chat archives. Move models, logs, and history to `dirs::data_local_dir()` / `dirs::cache_dir()` (`%LOCALAPPDATA%`) so they do not sync with roaming profiles.
- [ ] **Windows file-locking semantics**
  - Audit atomic saves and renames (`tempfile::NamedTempFile::persist`, `fs::rename`) in `creso-core` (`document/persist.rs`, `paths.rs`), `creso-history` (`log.rs`, `blobs.rs`, `fsutil.rs`), `creso-agents` (`chat_store.rs`, `profiles.rs`, `rewind.rs`), `creso-extensions` (`host.rs`, `addons.rs`), `creso-speech` (model downloads), `creso-projects` (`tree.rs`), and `creso-ui` (`agent_registry/*`, `agent_panel/profiles.rs`). Also check log rotation (`tracing-appender`) and the temporary native extension binaries (`crates/creso-extensions/src/host.rs`, deleted when the owning `Extension` is dropped). Open handles must not cause `ERROR_SHARING_VIOLATION` / `AccessDenied`.
- [ ] **Windows clipboard (files & images)**
  - File: `crates/creso-ui/src/clipboard.rs`
  - Verify pasting copied Explorer files (`CF_HDROP`) and screenshots (`CF_DIB` / PNG) into the Explorer and agent composer. Add a Windows fallback (like the macOS `NSPasteboard` one) only if GPUI misses a format.
- [ ] **Remote Companion on Windows**
  - Files: `crates/creso-remote/src/auth.rs` (no `0600` equivalent for `remote-devices.json` on Windows; consider an ACL limited to the current user), `crates/creso-remote/src/qr.rs` (LAN address detection).
  - LAN mode binds `0.0.0.0` and triggers a Windows Firewall prompt; make sure the UI explains it.

---

## Phase 3: Native Add-ons, Packaging, Signing & Updates

- [ ] **Build Windows native add-ons in CI**
  - Files: `scripts/package-addon.py`, `scripts/package-{color-picker,image-editor,joplin-extension}.sh`, `.github/workflows/extension-release.yml`
  - Build `windows-x86_64` (and optionally `windows-aarch64`) packages for `color-picker`, `image-editor`, and `joplin`. `package-addon.py` maps `platform.system()` to `windows` and `amd64` to `x86_64`, matching `std::env::consts` (`windows-x86_64`) for `AddonManifest::compatible`.
  - The package scripts are Bash. `package-addon.py` always stores the executable as `plugin`, and `crates/creso-extensions/src/addons/package.rs` reads `NATIVE_FILE = "plugin"`. Keep that and rely on `EXE_SUFFIX` when the bytes are written to a temp file (already the case in `temporary_executable`).
- [ ] **Windows installer & portable archive**
  - There is no CI build workflow to extend: macOS releases are built locally (`docs/releasing.md`), and `.github/workflows/release.yml` only publishes the Sparkle feed.
  - Add a Windows build workflow that ships an installer (MSI/WiX, Inno Setup/NSIS, or MSIX with a WinGet manifest) plus a portable `.zip` for `x86_64-pc-windows-msvc`.
- [ ] **Authenticode code signing**
  - Sign `cresoedit.exe`, the native extension binaries, and the installer (for example with Azure Trusted Signing or an Authenticode certificate) to avoid SmartScreen blocks.
- [ ] **Update flow**
  - Distribute updates through WinGet / MSIX, or reuse the GitHub Releases update notification from the Linux port.

---

## Verification Matrix (Before Shipping Windows v1)

- [ ] **Window & DPI:** High-DPI scaling (125%, 150%, 200%), multi-monitor mixed-DPI restore, no stray console windows on launch or for background commands.
- [ ] **Core editor:** Syntax highlighting, Tree-sitter WASM add-ons, Quick Open, project search, Git status/diff/blame/commit, local history restore, ConPTY terminal (`pwsh` / `cmd`).
- [ ] **Agents:** CLI detection (`.exe` / `.cmd`), install/update/login flow, ACP and Codex sessions, `C:\...` and `file:///C:/...` links in chat.
- [ ] **Clipboard & DnD:** Text copy/paste, Snipping Tool image paste, file drag-and-drop from File Explorer.
- [ ] **Native extensions:** Install and run `color-picker`, `image-editor`, and `joplin` from the signed catalog.
- [ ] **Speech:** Model download, offline Whisper dictation (WASAPI microphone), and Piper TTS playback.
- [ ] **Remote Companion:** Local HTTP/WebSocket server, Windows Firewall prompt, QR pairing.
