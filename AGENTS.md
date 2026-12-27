# AGENTS.md — CresoEdit

Canonical agent context and quality rules for every code change.

`cresohq/cresoedit` starts at `v1.0.0` with a clean history. No big-bang rewrites — keep splitting large files intentionally (§3).

## Remotes
- App: [`cresohq/cresoedit`](https://github.com/cresohq/cresoedit)
- Extensions & catalog: [`cresohq/cresoedit-addons`](https://github.com/cresohq/cresoedit-addons)

Owner constant in code: `GITHUB_OWNER` in `crates/creso-extensions/src/addons/catalog.rs` (`cresohq`). Scripts and workflows must mirror the same value.

The extension API (`extension::VERSION`) and session protocol (`session::VERSION`) are stable from version 1 on under the **N-1 rule**: a breaking change bumps `VERSION` by one, keeps one adapter and fixtures (`compat/fixtures/v<N>/` or `compat/fixtures/session-v<N>/`) for the immediately preceding version (`VERSION - 1`), and deletes any older adapter (`OLDEST_EXTENSION_API` and `OLDEST_SESSION_API` follow `VERSION - 1`). Update and version every extension in `extensions/` in the same PR. Adapters live in `crates/creso-extensions/src/addons/extension/compat.rs` and `crates/creso-extensions/src/addons/extension/compat/session.rs`.

SDK types are `#[non_exhaustive]`, so the host's matches on them end in `_` arms that the compiler no longer checks: when you add an SDK variant, search the host crates for `_ =>` arms on that enum and handle the new variant there.

## Workspace overview
- `creso-core`: Pure Rust editor and domain logic (no UI dependencies).
- `creso-projects`: Project manager, file-tree indexer, quick-open search, and file watcher.
- `creso-git`: Git engine (status, diffs, branches, stage/commit/push/pull, worktrees, gutter markers).
- `creso-github`: GitHub through the `gh` CLI (detection, pull requests, issues); parsing only, no own API client.
- `creso-history`: Local file history (every version of project files seen on disk, restoring earlier versions, undoing one agent turn's file changes with a three-way merge).
- `creso-pilot`: Creso Pilot logic without UI (queue, provider fallback, state machine, workflow prompt, per-project storage).
- `creso-terminal`: PTY session and VT100 emulation.
- `creso-agents`: Agent hub, protocols (ACP/Codex), chat store, profiles, CLI manager, delegated runs (a host trait connects them to the app).
- `creso-i18n`: Every interface text by language (`locales/<language>/<area>.toml`, compiled in), used by the UI crates only.
- `creso-extensions` / `creso-extension-api`: Native extensions, catalog, color API. `creso-extension-api` is the extension SDK: published on crates.io under its own semver version and `MIT OR Apache-2.0` (every other crate stays `publish = false` and GPL); see "Publish the extension SDK" in `docs/releasing.md`.
- `creso-speech`: Local Whisper models (download/cache) and offline transcription (FFI only here).
- `creso-live`: Live calls of the phone app without UI (conversation state, agent tools `live_*`, spoken permissions, reading chat replies aloud, the voice program `cresoedit-voice` built by `scripts/build-voice.sh`).
- `creso-remote`: Remote Companion server (versioned `/api/v1` REST + WebSocket API, pairing and auth, embedded mobile PWA).
- `creso-media`: Local video playback through the system `ffmpeg`/`ffprobe` (probing, frame and PCM decoding, playback clock, `rodio` output, PCM sound that arrives in pieces); no codecs in the binary.
- `creso-ssh`: Remote SSH projects (OpenSSH connection multiplexing, remote paths `ssh://host/path`, file reads and atomic saves, listing, search, the optional watch helper, askpass prompts). Other crates route remote paths through its connection registry and never fall back to local execution.
- `creso-setup`: Per-user Windows setup program (`cresoedit-setup.exe` with the portable ZIP appended): install, upgrade with rollback, and uninstall, limited to files and registry entries its install record names; opt-in Explorer menu and `PATH` entries. No UI toolkit.
- `creso-update`: In-app updates for the Linux packages (GitHub release lookup, checksum, replacing the AppImage / `.tar.gz` install, `.deb` download) and of the `creso` command on Linux and macOS (`creso update`). macOS updates of the app stay with Sparkle in `creso-ui`.
- `creso-ui`: Native GPU UI on `gpui-kit` (GPUI), including window and workspace integration.
- `creso-ui-*`: Shared UI actions and helpers, extension views, terminal, Git and GitHub views, Pilot and routines, and agent session integration.
- `creso-cli`: Agent chat in the terminal (binary `creso`) on `creso-agents`, `creso-core`, and `creso-update`; never depends on `gpui`, `gpui-kit`, or `creso-ui*`.
- `creso-app`: Thin binary entrypoint (`cresoedit`).
- `mobile/`: Phone app for the Remote Companion (Kotlin, Compose Multiplatform; Android and iPhone). Its own Gradle project outside the Cargo workspace, so `check.sh` never builds it; CI does when it or `creso-remote` changes. Its license is the GPL with additional permissions (`mobile/LICENSE`), so do not copy outside contributions from the rest of the repository into it without their authors' consent. Read `mobile/README.md` before touching it. API changes in `creso-remote` re-record `crates/creso-remote/tests/api-fixtures/`, which the app's tests read.
- `vendor/`: Patched upstream crates (currently `gpui-base`, `gpui-component`, `gpui-fast`, `gpui-fast-linux`, and `gpui-fast-wgpu`, via `[patch.crates-io]`). Read `vendor/README.md` before touching them or upgrading `gpui-kit`/`ropey`; keep changes minimal and listed there.

## 1. Architecture
- **100% native Rust + GPUI (`gpui-kit`)** — never introduce browser, WebView, Electron, or JS application logic. The one exception is the phone app in `mobile/`: Kotlin with Compose Multiplatform, native as well and without a WebView.
- **Strict crate boundaries**:
  - Library crates (`creso-core`, `creso-projects`, `creso-git`, `creso-github`, `creso-history`, `creso-pilot`, `creso-terminal`, `creso-agents`, `creso-extensions`, `creso-extension-api`, `creso-speech`, `creso-live`, `creso-remote`, `creso-media`, `creso-ssh`, `creso-setup`, `creso-update`, `creso-i18n`) must **never** depend on `gpui` or `gpui-kit`.
  - UI code lives in `creso-ui` and `creso-ui-*`. Subsystem crates receive workspace services through host interfaces and never depend on `creso-ui`.
  - `creso-app` is a thin binary entrypoint (logging, bootstrap, OS integration).
- **No blocking work on the UI thread**: file I/O, directory walks, Git calls, Tree-sitter init, and subprocesses always run asynchronously on the background executor.
  - Enforced in `creso-ui` by `crates/creso-ui/clippy.toml` (`disallowed-methods`: `std::fs`, `Path::exists/is_file/is_dir/canonicalize/…`, `thread::sleep`, waiting on subprocesses). Code that really runs off the UI thread opts out as narrowly as possible (on the `async move` block or a background-only helper) with `#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]`.
  - Remaining UI-thread exceptions use `reason = "legacy UI-thread I/O: …"`. Their count is ratcheted in `check.sh` (`legacy_ui_io_limit`): never add one; lower the limit when you remove one.
  - `crates/creso-ui/clippy.toml` replaces the workspace `clippy.toml` for that crate; keep shared settings (e.g. `doc-valid-idents`) identical — `check.sh` verifies it.
- **Interface texts live in `crates/creso-i18n/locales/en`**, not in code: look them up with `tr!` / `tr_n!` ([docs/translating.md](docs/translating.md)). Add or change the translation in every other language folder (`zh-CN`, terms in its `GLOSSARY.md`) in the same change. Prompts and answers for agents, GitHub texts, logs, and identifiers stay English literals. `scripts/check-ui-texts.py` (part of `check.sh`) rejects new literals.
- **No OS system modals**: confirmations, notices, and choices are themed in-app dialogs (`crate::modals::ConfirmDialog` in `creso-ui`, or `window.open_dialog` for custom content), never `Window::prompt` alert sheets. `gpui::Window::prompt` and `gpui::App::set_prompt_builder` are in `disallowed-methods` of every `crates/creso-ui*/clippy.toml`, and `check.sh` rejects `PromptLevel`, `PromptButton`, and `set_prompt_builder`. Native file and folder pickers (`prompt_for_paths`, `prompt_for_new_path`) stay allowed.

## 2. Forbidden shortcuts ("no cheating")
- **No `unsafe`** (`unsafe_code = "forbid"` in the workspace).
- **No `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, `unimplemented!()`, or `dbg!()`** in production code. Propagate errors with `Result<T, E>` (`thiserror` in library crates; `anyhow` only in `creso-app`).
- **No `#[allow(...)]`** to silence warnings. If a lint exception is truly unavoidable, use `#[expect(lint_name, reason = "clear justification")]`.
- **No unchecked slice indexing (`slice[i]`)** — use `.get(i)` or iterators.
- **No `println!`/`eprintln!`** — use `tracing::{info, warn, error, debug, trace}`.
- **Do not weaken workspace lints** just to make code compile.

## 3. Code structure
- Small, focused modules and functions with clear responsibility (no god files).
- Write or extract new `creso-ui` logic so it is **testable without GPUI** (pure functions, small state types, parsers, mappers). Keep views thin.
- **Hard file-size ratchet (`800` LOC hard limit, `700` LOC soft warning):** enforced by `./scripts/check-file-sizes.sh` + `scripts/file-size-allowlist.txt`. New files must stay `<= 800` lines, and existing allowlisted files may only shrink (never grow). Split into focused modules instead of padding files up to a limit.
  - The soft warning is only printed for files you changed (vs. `HEAD`, or `CRESO_FILE_SIZE_BASE` in CI). If you touch a file that warns, leave it smaller than you found it. `CRESO_FILE_SIZE_WARN_ALL=1` lists every file.
- **Tests live next to, not inside, large modules:** an inline `#[cfg(test)] mod … { … }` may have at most `100` lines (enforced by the size guard). Larger suites go in a sibling file — `foo.rs` declares `#[cfg(test)] mod tests;` and the tests live in `foo/tests.rs` (`mod.rs`/`lib.rs`: `tests.rs` in the same directory). This keeps the size limits measuring production code.

### 3.1 Performance & Modularity Guardrails
- **Do not grow `CresoWorkspace` as a dumping ground:** New panels, overlays, or independent features belong in their own sub-module and dedicated GPUI entity (or isolated state struct) rather than adding loose fields and `cx.notify()` calls to `CresoWorkspace`.
- **Lazy & incremental by default:** Never eagerly JIT-compile grammars, load ML models, or walk the full project on startup or single-file saves. Load heavy resources on first use and update indexes/reloads incrementally (`SymbolIndex::update_files`, `ChangedPaths`).
- **Zero-allocation idle loops:** Every periodic timer or background sync loop must gate work on a cheap revision/fingerprint check so idle ticks perform zero deep clones, zero diffs, and zero unnecessary `cx.notify()` calls.
- **Share immutable buffers (`Arc`):** Share large immutable payloads (Git `HEAD` text, archived chat DTOs, buffer snapshots for off-thread analysis) via `Arc<str>` / `Arc<T>` instead of duplicating `String`/`Vec` copies per tab or tick.
- **Keep embedded assets lean:** High-resolution branding originals belong in `assets/branding/` (never inside `crates/*/assets/`). Embedded asset budgets (`crates/creso-ui/assets` <= 3 MiB, individual files <= 512 KiB, UI PNGs <= 512×512 px) are enforced by `./scripts/check-assets.sh`.
- **Shared Wasmtime engines:** Never instantiate a new `wasmtime::Engine` per grammar or plugin; reuse the centralized shared engines (`language_addons.rs`, `editor_api.rs`), enforced by `check.sh`.

### 3.2 Retained rendering (`gpui-fast`)
`gpui-fast` reuses a view from the last frame unless something it read changed. These rules keep views reusable:
- **What a view reads in `render` is its dependency.** Reading an entity (`read`, `update`) or a global (`global`, `try_global`) rebuilds the view when that entity is notified or the global is updated. Reading `CresoWorkspace` in a child view's `render` rebuilds it on every workspace notify. Prefer state in the child's own entity, pushed models (`set_model` + `cx.notify()` only on change), and reading the workspace in event handlers, which records nothing.
- **Any `update_global`/`global_mut` counts as a change**, even when the value stays the same. Compare first and mutate only when the value differs, especially in code that runs per frame.
- **Do not `update` entities while drawing** (in `render`, row builders, element callbacks) unless the entity is the view being built. An update while the window draws counts as a write, and every other subtree that read the entity is rebuilt. Use `read` where no `Context<T>` is needed, and build listeners from a `WeakEntity` instead of `cx.listener`.
- **Mutations in a render without `cx.notify()` are invisible to retained views** that were not rebuilt in that frame. Notify when render-time state changes what other views show.
- **`.cached(style)` needs a definite slot:** use it when the outer size is known from the style (fixed width/height or `flex_1` in a sized parent). The cached view's root must fill the slot itself (`size_full()`/`w_full()`). Under a cached ancestor, a dirty child view must also be cached, or the ancestor is rebuilt instead of spliced.
- **A `list`/`uniform_list` only reuses its painted rows** while the view that renders it is notified by nothing but the scroll. Keep timers, inputs, and other changing state out of that view (see `agent_panel/conversation/timeline.rs`, `ElapsedClock` in `agent_panel/surface.rs`).
- **Measure with real events:** a frame drawn after `Window::refresh()` bypasses all retained views and scroll layers. Count renders with `RUST_LOG=creso_render=trace` in debug builds (`docs/performance.md`).

### 3.3 New features: free when unused, configurable
The last releases were spent on performance. A new feature must not give any of it back.
- **Unused means free.** A feature that is turned off, hidden, or not in use does no work: no timers, no subscriptions that fire on edits or scrolls, no reads in `render`, no per-frame computation, no eager loading. It is not enough to hide the result.
- **Per-keystroke and per-frame work** (editor drawing, gutter, overlays, scrolling, typing) is limited to the visible viewport and skipped by a cheap revision check when nothing changed.
- **Render counts are guarded.** `./scripts/perf-check.sh` (part of `check.sh`) replays typing, cursor, and scroll scenarios in a headless workspace and compares the renders per view with `crates/creso-ui/perf-baseline.json` (on Linux: `perf-baseline-linux.json`, on Windows: `perf-baseline-windows.json`). More renders than the baseline fails the check: find the extra notify or render-time read instead of raising the number. When renders drop, lock in the gain with `./scripts/perf-check.sh --update`. Add a scenario to `crates/creso-ui/src/perf_harness/scenarios.rs` when a feature adds work to a path the existing scenarios do not cover. Put the counts in the PR or the final report. Explain any baseline increase in the PR.
- **Settings by default.** Add a setting (Settings modal and config) when a feature has an ongoing cost, changes how the editor looks or behaves, or reasonable users could want it off. When in doubt, add the setting. New behavior that costs something or changes what existing users see starts disabled unless the issue says otherwise.
- **Pick the faster design** when two designs give the same result, without asking. Do not trade away features to get it.

## 4. Testing (required)
- **Library crates:** Every change to non-trivial logic ships new or extended unit tests. Without tests, the task is not done.
- **Data-structure-heavy code** (rope buffer, cursor, undo/redo, layout, diff/hunk logic, index/search) also uses property tests (`proptest`) where it pays off.
- **`creso-ui`:** No requirement for view/GPUI widget tests. Once behavior goes beyond rendering (sorting, filtering, state machines, path logic, formatting), move it into a testable module — with tests.
- **No coverage percentage mandate.** The bar is: new/changed logic is covered by targeted tests, not a global quota.
- In `#[cfg(test)]` modules, `#[expect(clippy::unwrap_used, reason = "...")]` is allowed as an exception; prefer `?`-style tests (`fn test() -> Result<(), Box<dyn Error>>`).

## 5. Definition of done
A task is complete only when:
1. `./scripts/check.sh` (for a small change: `--small`, see below) passes with **0 Rust warnings** **for the agent's own changes** (see §5.1):
   - `cargo fmt --all -- --check`
   - `cargo clippy --locked --workspace --all-targets -- -D warnings`
   - Rust tests: `cargo nextest run --locked --workspace` plus the doctests (`cargo test --doc`); without `cargo-nextest`, `cargo test --locked --workspace`
   - `cargo doc --locked --workspace --no-deps --document-private-items` with `RUSTDOCFLAGS="-D warnings"`
   - Render-count check (`./scripts/perf-check.sh`, §3.3)
   - Remote Companion JavaScript tests (`node --test crates/creso-remote/tests/*.test.mjs`; skipped with a warning without `node` locally, required in CI)
   - Anti-shortcut audit, interface text audit, embedded asset budget guard, and file-size guard passed
   - `cargo deny --locked check` passed
2. The testing requirements in §4 are met for the changed logic.
3. **Changelog:** User-visible behavior changes (features, fixes, UX) get a short
   English bullet under **`Unreleased`** in [CHANGELOG.md](CHANGELOG.md) in the
   same session as the code change. Skip pure refactors, internal cleanups, and
   agent-only docs unless they affect users. Match the existing tone (what the
   user notices, not implementation detail). Do not invent a version heading —
   release notes move out of `Unreleased` when a version is cut.
   Changes to the phone app go into [mobile/CHANGELOG.md](mobile/CHANGELOG.md)
   instead: it has its own releases (`docs/releasing.md`, "Phone app releases").
   **Credit outside reporters:** when the change comes from an issue or PR
   opened by someone other than the maintainer (`bwfront`) or a bot, end the
   bullet with `Thanks @<login> for reporting (#<issue>).` (for a PR:
   `Thanks @<login> for the contribution (#<pr>).`). Check the author with
   `gh issue view <n> --json author`.
4. **User documentation:** User-visible behavior changes (new or changed
   settings, shortcuts, or features, and removed features) update the user docs
   in [`docs/user/`](docs/user/README.md) in the same change. Agents in
   CresoEdit chats answer from these files through the built-in MCP server
   (`search_docs`, `get_doc`). Tests fail when a `config.toml` key has no row in
   `docs/user/settings.md` or the shortcut tables in
   `docs/user/keyboard-shortcuts.md` are stale (regenerate them with
   `CRESO_UPDATE_DOCS=1 cargo test -p creso-ui-shared shortcut_docs`).

**Quick checks while working:** `./scripts/check.sh --changed` runs the source checks plus Clippy, rustdoc, and tests only for the packages your change touches and every package that depends on them (`scripts/check-scope.py`), and the render-count, JavaScript, and `cargo-deny` checks only when they are affected. Use it during implementation and after review fixes. It ends with `QUICK CHECKS PASSED (not a merge gate …)`: the full `./scripts/check.sh` still has to pass once on the final state.

**Small changes:** `./scripts/check.sh --small` replaces the full check, also as the merge gate, and ends with `SMALL CHANGE CHECKS PASSED.` It runs the source checks plus Clippy, rustdoc, and tests of the one package you changed, without its dependents (and the render counts for `creso-ui`). Use it, and do not run the full check or `--changed`, when all of this holds:
- The change stays inside one package and does not touch manifests, `vendor/`, or the extension SDK (the script refuses those).
- No public item that other crates use changes its signature or its meaning.
- It is small and easy to oversee: a text, an icon, a color, a list entry, or a fix in one function with its tests.

Do not use it for concurrency, file writes and other data-loss risks, security, protocols, or saved formats. The full check still runs on `main` before every release.

**No code, no checks:** A change without code (Markdown, changelog, or version records such as `extensions/released.toml`) needs no `check.sh` run, neither the full one nor `--changed`. Code is everything that is built, run, or read by the app: Rust, scripts, workflows, manifests, assets, and configuration.

Read the end of the `check.sh` output: only a final `CHECKS PASSED.` line means green. Output-filtering command wrappers can swallow compiler errors (an empty output is **not** success), so run `check.sh`/`cargo` unfiltered (e.g. `rtk proxy ./scripts/check.sh`).

The size guard warns at 700 lines and enforces an 800-line hard limit (with a shrinking-only ratchet in `scripts/file-size-allowlist.txt`). Release performance budgets can be checked on macOS with `./scripts/bench.sh --check-budgets`. Dependency duplicates are reported as warnings in the CI `deny` job. For local checks, install `cargo-deny` with `cargo install --locked cargo-deny --version 0.22.2` and `cargo-nextest` with `cargo install --locked cargo-nextest` (it runs the test binaries in parallel; `check.sh` falls back to `cargo test` without it).

### 5.1 Own failures only (multi-agent)
Before editing files in a shared checkout, or when `check.sh` / Clippy reports failures outside your changes, call `list_active_agents` on the built-in `cresoedit` MCP server to see which other agents are working in this repository and on which files.

- **Fix** diagnostics caused by *this* session's edits (or when no other agent is touching those files and the user asks to fix them).
- **Leave alone** files or unrelated failures owned by another active agent — report them briefly and consider your change done once your own edits are clean.
- **Fallback (started outside CresoEdit, without the `cresoedit` MCP server):** do not fix pre-existing or unrelated failures outside your assigned task unless the user explicitly asks.

## 6. Build / Cargo disk hygiene
A full debug or release `target/` is multi‑GB. Duplicate target trees (extra `CARGO_TARGET_DIR`, agent worktrees each running `cargo`) are what blew past ~90 GB — prevent that; do not rely on later cleanup.

### 6.1 Test builds yes, releases no — and clean up after yourself
**Build and run the app to check your own change.** A test build that you start, use, and then delete saves the user manual testing. This is allowed without asking:
- debug builds (`cargo run`, `target/debug/cresoedit`), also with a throwaway config/data dir
- a release build or app bundle when the change is about packaging, startup, bundled resources, or behavior that only shows in a bundle: `CRESO_BUNDLE_DIR="$PWD/target/agent-bundle/CresoEdit.app" ./scripts/bundle-macos.sh` on macOS, `./scripts/package-linux.sh` into `target/` on Linux

**Never without an explicit allow from the user in the current session:** signing with a real identity, notarizing, DMG/Sparkle artefacts, GitHub releases, publishing a feed, or anything else that ships a build to users. Never write to `dist/` (the user's own app lives there) or to `/Applications`.

**Clean up before you finish, also on failure:** quit every app instance you started, delete `target/agent-bundle/` and any package you produced, and run `./scripts/prune-build-artifacts.sh --release` after a release build. Leave no extra `target` trees behind (§6.2).

### 6.2 Shared `target/` and prune
- Prefer the default workspace `CARGO_TARGET_DIR` (`<repo>/target`); do not invent a new one per test or agent run. Reuse that same dir for successive builds/tests.
- If a git worktree is unavoidable, point `CARGO_TARGET_DIR` at the **main checkout’s** `target/` so artefacts are not duplicated.
- **Creso Pilot runs** build in their own folder per slot: the Pilot's Rust template sets `CARGO_TARGET_DIR={project}/target/pilot-{slot}` (slots 1–4, reused across runs, also exported as `CRESO_PILOT_SLOT`), so parallel runs do not wait on each other's Cargo lock. Keep the `CARGO_TARGET_DIR` a Pilot run was started with. When `CRESO_PILOT_GATE` is set, run `check.sh` (full and `--changed`) and other workspace-wide builds or test runs through it (`"$CRESO_PILOT_GATE" ./scripts/check.sh`): it waits until no other Pilot run on the machine is checking, so parallel runs do not overload it.
- Never touch `dist/` (§6.1); bundle into `target/agent-bundle/` instead.
- Only create a temporary build directory when isolation is truly required. Delete every directory **you** created after the run (**including on failure**), but only after confirming no other `cargo`/`rustc` process is using it (e.g. no matching `CARGO_TARGET_DIR` / cwd locks).
- After finishing, remove obsolete test packages and reproducible Cargo intermediates you produced; never leave abandoned worktrees or extra target trees behind.
- **Auto-prune:** `./scripts/prune-build-artifacts.sh` caps `target/debug/incremental` (default 3 GiB), removes builds of our own crates in `target/debug/build` older than 48 h (Cargo never does), drops `target/doc` (all also in every `target/pilot-*` slot folder), clears Sparkle appcast caches, and removes stale `target/release` (default after 36 h, or immediately with `--release`). `./scripts/check.sh` runs it at the end; a Cursor `stop` hook also runs it. If disk is tight mid-session, run it yourself (add `--release` after a release build).

### 6.3 Release checklist

When the user asks for a release, that is the authorization for every step below, including signing and notarizing through the workflows. Do all of them yourself, watch the workflows until they are green, and fix what fails. Do not hand steps or manual tests to the user; ask only for what nobody else can give (a password or Keychain prompt on the Mac, the `crates-io` approval).

A stable app release follows [docs/releasing.md](docs/releasing.md) in this order:
1. [Extension list empty](docs/releasing.md#publish-extensions-before-each-app-release): `python3 -I scripts/extensions-to-release.py` lists nothing (the release script and workflows refuse otherwise).
2. [Branch cleanup](docs/releasing.md#clean-up-merged-branches): `python3 -I scripts/prune-merged-branches.py`, then `--delete`.
3. [User docs](docs/releasing.md#check-the-user-documentation): every **Unreleased** changelog entry is reflected in `docs/user/`.
4. [Signing rehearsal](docs/releasing.md#rehearse-the-signed-creso-build): run **CLI Packages** with `macos=signed` on `main` and wait until it is green, before anything is tagged.
5. [Changelog](docs/releasing.md#release): move **Unreleased** under the new version and open it with `### Highlights` (3–5 bullets, plus a closing bullet thanking every `@login` credited in the release's entries).
6. [Phone app](docs/releasing.md#phone-app-releases): when `python3 -I scripts/mobile-release.py state` says that it changed, release it under its own version before publishing the desktop draft. Its GitHub release stays a draft while the Android app is only for testers on Google Play. Sending the Android app to Google (uploading or submitting anything in the Play Console) and the iPhone app to Apple (`scripts/ios-release.sh upload`, reviews) is not part of a release: the user allows each separately.
7. Tag and push the release commit.
8. The tag push starts the **App Release** workflow: it creates the draft and attaches the attested Linux, Windows, and `creso` packages and the signed macOS ZIP (built on `creso-mac`, which also signs the Windows setup program). Wait until it is green.
9. Check that the draft has every file, then publish it.
10. [After publishing](docs/releasing.md#after-publishing): the **Published Release** workflow publishes the Sparkle feed, rebuilds the website, updates the README download links, the Homebrew cask, and the `creso` formula, and posts the announcement. Check that it is green; do failed steps by hand. Update the [AUR package](docs/releasing.md#update-the-aur-package) by hand.
11. [Website](docs/releasing.md#update-the-website): end the report with the blog post and copy recommendation.

## 7. Autonomous issue work
These rules apply whenever an agent implements a GitHub issue: unattended (for example a Creso Pilot run) or because the user asked in a chat ("work on #12", `/work-issue 12`). In a chat, ask product questions directly instead of labeling the issue `agent:blocked`, and follow the user when they ask for something different (for example committing straight to `main`). Interactive work that is not tied to an issue keeps the Git rules below.

Creso Pilot runs unattended work: it starts one agent per `agent:ready` issue and skips issues whose `platform:` label names another operating system than the machine it runs on (§7.1).

### 7.1 Issues
- Unattended work starts only from an open issue in `cresohq/cresoedit` with the `agent:ready` label (in a chat, the user's request is enough). The user writes the issue or asks an agent to write it from the [agent task template](.github/ISSUE_TEMPLATE/agent-task.md).
- **Platform label.** An issue labeled `platform:linux`, `platform:macos`, or `platform:windows` must be implemented, checked (`./scripts/check.sh`), and tested in the app on a machine that runs that operating system, by an agent running on that machine itself: not through SSH, a VM, or cross-compilation from another machine. Windows is the one exception for VMs: a local Windows 11 x64 guest counts as a Windows machine when the agent runs inside the guest. A guest cannot show GPU drawing, DPI scaling, several monitors, keyboard layouts and IME, microphone, or audible sound: list such checks as remaining manual tests (§7.3) instead of calling them verified. On any other machine, do not start it: leave the labels as they are and tell the user (Creso Pilot skips it there). Add the label when writing an issue whose acceptance criteria need that OS to build, run, or verify the change.
- **Decide technical questions yourself** (§3.3). **Do not guess on product questions** (scope, naming, defaults the issue does not settle, UI that users will see in a way the issue does not describe). Ask them in an issue comment, replace `agent:ready` with `agent:blocked`, and stop.

**Writing an issue.** When the user asks to turn something into an issue (in any chat, or with `/issue`), or you find out-of-scope work during a task:
1. Search open and closed issues (`gh issue list --state all --search "<keywords>"`). Comment on or update an existing issue instead of opening a duplicate.
2. Read the code involved so the issue names the real files, the current behavior, and the constraints. Do not implement anything.
3. One issue is one feature the user notices, with all its parts as acceptance criteria. Do not split by layer or step (protocol, backend, view, saving, publishing): every issue costs its own `check.sh` run, review, and merge, and every split adds a dependency and merge conflicts. Size is not a reason to split: an agent run takes minutes, not hours. Split only into separate features that each make sense to a user on their own, and write `Depends on #N` where the order matters.
4. Fill in every section of the template and create the issue with `gh issue create --title … --body-file …`. Product decisions the user has not made go under **Open questions**; do not answer them yourself.
5. Add one type label: `bug`, `enhancement`, `performance`, or `documentation`, plus a platform label when the work needs a specific OS (see above). When the user asked for the issue and **Open questions** says `None.`, also add `agent:ready`, unless the user says not to. With open questions, or for out-of-scope issues you open yourself during a task, leave it off.
6. Reply with the issue link and the open questions, if any.

### 7.2 Workflow per issue
1. Replace `agent:ready` with `agent:working`. Create a branch `agent/<issue-number>-<short-slug>` from the latest `origin/main` in a git worktree, with `CARGO_TARGET_DIR` pointing at the main checkout's `target/` (§6.2).
2. Post a short plan as an issue comment: files and modules, approach, settings, expected performance impact.
3. Implement it with tests (§4), a changelog entry, and the matching `docs/user/` update (§5). Stay inside the issue's scope; open a new issue (without `agent:ready`) for anything else you find. Check your work with `./scripts/check.sh --changed` (§5) until it passes.
4. Review your own diff against `origin/main` with a fresh reviewer (the `code-review` skill or a separate review agent). Fix every confirmed finding and run `./scripts/check.sh --changed` again.
5. Commit, then run the full `./scripts/check.sh` **once** (for a small change `--small` instead, §5) until it ends with `CHECKS PASSED.` (fix failures, commit, and rerun). Do not run the full check before the review: it would only have to run again. A branch made from `main` has no "other agent's" failures: if `main` itself is red, comment on the issue, label it `agent:blocked`, and stop.
6. Open a PR titled like a commit and starting with `Closes #<issue>`. The body covers what changed, new settings and their defaults, performance numbers (§3.3), risk, what you verified, and any remaining manual checks (§7.3).
7. Do not wait for CI. GitHub's macOS runners are often not assigned for a long time, so the local `./scripts/check.sh` on the final, fully committed branch is the merge gate. CI still runs on the PR for information: if a job has already failed when you look, fix it. Then merge (§7.3).
8. Afterwards, remove the worktree and the local branch. The next issue starts from the new `origin/main`.
9. **Thank outside reporters:** when the issue was opened by someone other than the maintainer (`bwfront`) or a bot, post a short, friendly English comment on the issue once the PR is merged: thank them by `@<login>`, say in one sentence what changed, link the PR, and say it ships with the next release. Skip it when the PR was handed over unmerged.

Never push to `main` directly in autonomous mode, and never sign, release, or publish builds (§6.1). Test builds are fine and expected (§7.3).

### 7.3 Merge or hand over
**Merge it yourself** (`gh pr merge --squash --delete-branch`) when all of these hold: `check.sh` (for a small change `--small`, §5) passed locally on the final commit with no uncommitted changes, no CI job has failed (pending jobs do not block), the review left no open findings, and your own test in the app (below) found nothing open. A remaining human check alone does not block merging. Exception: Creso Pilot set to "Open a pull request" never merges (its prompt says so); in its "Merge into the base branch" mode CresoEdit merges for you.

**Test it yourself first.** Before you merge or hand anything over, build the app (§6.1), start it with a throwaway config, and walk through the steps a person would: drive it with the `run` skill or computer use, take screenshots, and compare against `main` where behavior should be unchanged. Fix what you find. Write in the PR which steps you checked yourself and how.

**Manual test notes.** Decide for each issue whether any meaningful uncertainty remains after your own checks. No category of change automatically requires user testing. Complete any checks an agent can perform, including clicking through the app. Record completed checks in the verification summary. Never ask the user to repeat them.

Only if a remaining check genuinely requires a person, explain why and list the remaining steps, expected behavior, and signs of regression in the PR's **Manual test** section and Pilot's manual test block. Add `needs-manual-test` to the PR in that case, even if merged. Otherwise omit both sections and the label.

**Hand over without merging** only when a gate above fails and you cannot fix it, or the issue says not to merge. Leave the PR open and say why in the PR. Apply the same manual test rule above.

If `main` moved after your full check (for example because another agent merged in parallel), rebase onto it before merging. If the new commits on `main` contain no code (§5) and the rebase has no conflicts, merge without another check. Otherwise, without conflicts, `./scripts/check.sh --changed` on the rebased branch is enough: it rebuilds and tests your packages and everything that depends on them against the new `main`, and the source checks (size ratchets, audits) always cover the whole repository. After resolving conflicts, run the full `check.sh` again. Push, then merge.

## Git
The target remote is `cresohq/cresoedit`. In interactive sessions, push changes, including to `main`, when the task is complete. Work on a GitHub issue goes through a PR (§7).

### Commit / push identity (required)
Agents must use **only the active Git profile selected for this workspace** (CresoEdit Git profile picker). Never hardcode a name or email. Never use the global Git identity.

Before the first `commit` / `amend` / `push` in a session, resolve and apply the active profile:

```bash
./scripts/resolve-git-identity.py --apply
```

That prints the active `name` / `email` (from local git config, or from the CresoEdit profile binding for this repo root) and writes it into this repo’s local git config. If it exits non-zero, **stop** and tell the user to pick a Git profile in CresoEdit — do not invent an identity and do not fall back to `git config --global`.

Do **not**:

- hardcode or paste any `user.name` / `user.email` into docs, prompts, or commands
- pass `--author` (or other flags) that override commit identity
- export `GIT_AUTHOR_*` / `GIT_COMMITTER_*` to any identity other than the resolved active profile
- use the global Git config when it differs from the active workspace profile

### Private plans (`.plans/`)
`.plans/` is ignored by this repo. On the maintainer's machines it is its own private Git repository, so plans and hand-over notes (marketing, manual tests, drafts) stay in sync between macOS and Linux. Put untracked planning or hand-over files there, not in the repo root. Skip this section when `.plans/.git` does not exist.

- **Before reading or editing anything in `.plans/`:** `git -C .plans pull --rebase --autostash`
- **After changing files there** (in the same session, without asking):
  ```bash
  git -C .plans config user.name "$(./scripts/resolve-git-identity.py | cut -f1)"
  git -C .plans config user.email "$(./scripts/resolve-git-identity.py | cut -f2)"
  git -C .plans add -A
  git -C .plans commit -m "<what changed>"
  git -C .plans push
  ```
  If the push is rejected, run the pull again and push once more. On a merge conflict, keep both versions' content and tell the user.
- Agent worktrees have no `.plans/`: read and write it in the main checkout.
- Never copy `.plans/` content into tracked files, issues, or PRs unless the user asks.
