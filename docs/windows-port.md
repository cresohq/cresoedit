# Windows Port Roadmap

Status: **Backlog (depends on [docs/linux-port.md](linux-port.md))**

This roadmap assumes the shared cross-platform work from [docs/linux-port.md](linux-port.md) is done first (`whisper-rs` feature gating, `secondary-` keybindings, platform-aware shortcut display, traffic-light inset removal & window controls, in-window menu, and multi-platform native add-on catalog support).

Everything listed below covers only the **Windows-specific** work on top of that baseline.

---

## Already Windows-Ready

- **UI runtime:** `gpui-kit` (`0.11`) natively supports Windows (DirectX, DirectWrite, Win32, and WinRT Speech).
- **Storage paths:** `dirs::config_dir()` / `dirs::data_dir()` map to `%APPDATA%` and `%LOCALAPPDATA%`.
- **Terminal PTY:** `portable-pty` uses ConPTY; `crates/creso-terminal/src/session.rs` already has a `#[cfg(windows)]` fallback via `COMSPEC` / `cmd.exe`.
- **Native extension binaries:** `crates/creso-extensions/src/host.rs` (`temporary_executable`) already appends `std::env::consts::EXE_SUFFIX` (`.exe`) and gates `PermissionsExt` behind `#[cfg(unix)]`.
- **Case-insensitive search:** `crates/creso-projects/src/content_search.rs` already checks `cfg!(any(target_os = "macos", windows))`.

---

## Phase 1: Compiling & Running on Windows (MSVC)

- [ ] **Configure `creso-app` as a Windows GUI subsystem with manifest & icon**
  - Files: `crates/creso-app/src/main.rs`, new `crates/creso-app/build.rs`, new Windows manifest & `.ico` asset
  - Add `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` so launching CresoEdit does not open an attached console window.
  - Embed a Windows application manifest (Per-Monitor V2 DPI awareness, UTF-8 active code page, common controls) and `.ico` resource via `build.rs` (`gpui-kit` enables `windows-manifest-provided-by-host`).
- [ ] **Verify `creso-speech` MSVC build (`whisper-rs` + `piper-rs`)**
  - File: `crates/creso-speech/Cargo.toml`
  - Verify `whisper.cpp`, `espeak-rs`, and `ort` (ONNX Runtime) compile and link cleanly with MSVC + CMake.
  - Confirm whether `onnxruntime.dll` needs to be bundled next to `cresoedit.exe` or linked statically.
- [ ] **Add Windows font fallbacks**
  - File: `crates/creso-core/src/font.rs`
  - Ensure `Cascadia Mono` / `Cascadia Code` / `Consolas` are included in the fallback order and avoid `.SystemUIFont` on Windows.
- [ ] **Add a Windows CI job**
  - File: `.github/workflows/ci.yml`
  - Add a `windows-latest` build/clippy/test job (and review `#[cfg(unix)]`-gated tests in `creso-agents`, `creso-extensions`, `creso-projects`, `creso-core`).

---

## Phase 2: Windows Subprocesses, Paths & Shell Behavior

- [ ] **Suppress flashing console windows for background subprocesses (`CREATE_NO_WINDOW`)**
  - Files:
    - `crates/creso-git/src/client.rs` (and `client/{status,blame,worktree,submodules}.rs`)
    - `crates/creso-projects/src/tree/index.rs`
    - `crates/creso-core/src/formatter.rs`
    - `crates/creso-extensions/src/{host,color_api,image_api}.rs`
    - `crates/creso-agents/src/{cli_manager,protocol/jsonrpc}.rs`
  - Create a small shared helper (using `std::os::windows::process::CommandExt::creation_flags(0x0800_0000)`) so background `git`, formatter, extension, and agent commands never flash a `conhost.exe` window.
- [ ] **Replace `/bin/sh` & Unix-only binary lookup in `creso-agents`**
  - File: `crates/creso-agents/src/cli_manager.rs`
  - Replace hardcoded `Command::new("/bin/sh")` in `spawn_streaming_shell_task` with PowerShell / `cmd.exe` on Windows and provide Windows-compatible install/update/login commands.
  - Extend `resolve_binary` and `is_executable_file` to resolve `.exe`, `.cmd`, and `.bat` shims (needed for npm-installed CLIs like `codex.cmd` / `claude.cmd`) and search standard Windows install dirs (`%APPDATA%\npm`, `%LOCALAPPDATA%\Programs`, `%USERPROFILE%\.cargo\bin`, etc.).
  - Extend `antigravity_manifest_platform()` if a Windows binary is published.
- [ ] **Improve default terminal shell selection on Windows**
  - File: `crates/creso-terminal/src/session.rs`
  - Prefer `pwsh.exe` or `powershell.exe` when available before falling back to `COMSPEC` / `cmd.exe`.
- [ ] **Handle Windows drive letters & `file:///` URIs**
  - Files:
    - `crates/creso-ui/src/agent_panel/conversation/markdown.rs`
    - `crates/creso-remote/web/markdown.js`
    - `crates/creso-core/src/urls.rs`
  - Ensure `C:\path\to\file.rs:42` and `file:///C:/path/to/file.rs#L10-L20` parse, normalize, and open cleanly without corrupting drive prefixes or separator comparisons.
- [ ] **Verify Windows file-locking semantics**
  - Audit atomic file saves (`tempfile::NamedTempFile::persist`), log rotation (`tracing-appender`), and temporary native extension binaries (`crates/creso-extensions/src/host.rs`) so open file handles never cause `ERROR_SHARING_VIOLATION` / `AccessDenied`.
- [ ] **Verify Windows clipboard (files & images)**
  - File: `crates/creso-ui/src/clipboard.rs`
  - Verify pasting copied Explorer files (`CF_HDROP`) and screenshots (`CF_DIB` / PNG) into Explorer and Agent Composer; add Windows fallback handling only if GPUI misses a format.

---

## Phase 3: Native Add-ons, Packaging, Signing & Updates

- [ ] **Build Windows native add-ons in CI**
  - Files: `scripts/package-addon.py`, `.github/workflows/extension-release.yml`
  - Build `windows-x86_64` (and optionally `windows-aarch64`) packages for `color-picker`, `image-editor`, and `joplin`.
  - Ensure `package-addon.py` and `crates/creso-extensions/src/addons/package.rs` accept `plugin.exe` (or consistently store the executable bytes and rely on `EXE_SUFFIX` on extraction).
- [ ] **Windows installer & portable archive**
  - File: `.github/workflows/release.yml`
  - Ship an installer (MSI/WiX, Inno Setup/NSIS, or MSIX/WinGet manifest) plus a portable `.zip` archive for `x86_64-pc-windows-msvc`.
- [ ] **Authenticode code signing**
  - Sign `cresoedit.exe`, bundled native extension binaries, and the installer (e.g., via Azure Trusted Signing or an Authenticode certificate) to avoid Windows SmartScreen blocks.
- [ ] **Update flow**
  - Distribute updates via WinGet / MSIX or reuse the lightweight GitHub Releases update notification from the Linux port.

---

## Verification Matrix (Before Shipping Windows v1)

- [ ] **Window & DPI:** High-DPI scaling (125%, 150%, 200%), multi-monitor mixed-DPI restore, no stray console windows on app launch or background commands.
- [ ] **Core editor:** Syntax highlighting, Tree-sitter WASM add-ons, Quick Open, project search, Git status/diff/blame/commit, ConPTY terminal (`pwsh` / `cmd`).
- [ ] **Agents:** CLI detection (`.exe` / `.cmd`), install/update/login flow, ACP & Codex sessions, `C:\...` and `file:///C:/...` links in chat.
- [ ] **Clipboard & DnD:** Text copy/paste, Snipping Tool image paste, file drag-and-drop from File Explorer.
- [ ] **Native extensions:** Install and run `color-picker`, `image-editor`, and `joplin` from the signed catalog.
- [ ] **Speech:** Offline Whisper dictation (WASAPI microphone) and Piper TTS playback, plus optional WinRT system speech check.
- [ ] **Remote Companion:** Local HTTP/WebSocket server, Windows Firewall prompt behavior, QR pairing.
