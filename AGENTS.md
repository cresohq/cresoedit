# AGENTS.md — CresoEdit

Canonical agent context and quality rules for every code change.

**Shared knowledge lives in files, not in an agent's own memory.** Several different agents work on this project, and none sees another's memory. When `.plans/.git` exists in the main checkout, read `.plans/entscheidungen.md` (the maintainer's decisions and machine notes) before you start a task, and add new lasting decisions there. Rules for every contributor go into this file or `docs/`. Do not save anything about this project in a private memory, even when your tool suggests it.

`cresohq/cresoedit` starts at `v1.0.0` with a clean history. No big-bang rewrites — keep splitting large files intentionally (§3).

## Remotes
- App: [`cresohq/cresoedit`](https://github.com/cresohq/cresoedit)
- Our extensions (Color Picker, GitHub Stars, Hex Editor, Image Editor, Joplin, PDF Viewer, Tables): [`cresohq/cresoedit-extensions`](https://github.com/cresohq/cresoedit-extensions), with its own `AGENTS.md`. Their issues and changes belong there.
- Extension catalog & downloads: [`cresohq/cresoedit-addons`](https://github.com/cresohq/cresoedit-addons)

Owner constant in code: `GITHUB_OWNER` in `crates/creso-extensions/src/addons/catalog.rs` (`cresohq`). Scripts and workflows must mirror the same value.

The extension API (`extension::VERSION`) and session protocol (`session::VERSION`) are stable from version 1 on under the **N-1 rule**: a breaking change bumps `VERSION` by one, keeps one adapter and fixtures (`compat/fixtures/v<N>/` or `compat/fixtures/session-v<N>/`) for the immediately preceding version (`VERSION - 1`), and deletes any older adapter (`OLDEST_EXTENSION_API` and `OLDEST_SESSION_API` follow `VERSION - 1`). Update the SDK's examples in the same PR. Adapters live in `crates/creso-extensions/src/addons/extension/compat.rs` and `crates/creso-extensions/src/addons/extension/compat/session.rs`.

Our own extensions use only the published SDK, like everybody else's. When one needs a change of the SDK or the editor, that takes two pull requests that link to each other, in this order: the SDK and the editor here (try the extension with it: `./scripts/check.sh --sdk <this checkout>` in the extensions repository), then the SDK on crates.io ([docs/releasing.md](docs/releasing.md#publish-the-extension-sdk)), then the extension. CI tries them with the current editor when the SDK or the extension system changes (`own-extensions.yml`).

SDK types are `#[non_exhaustive]`, so the host's matches on them end in `_` arms that the compiler no longer checks: when you add an SDK variant, search the host crates for `_ =>` arms on that enum and handle the new variant there.

## Workspace overview
Library crates (no UI):
- `creso-core`: editor and domain logic, and the log both programs write (`src/logging.rs`).
- `creso-projects`: project manager, file-tree index, quick open, file watcher.
- `creso-git`: Git engine. `creso-github`: GitHub through the `gh` CLI (parsing only, no own API client).
- `creso-history`: local file history and undoing one agent turn's file changes.
- `creso-pilot`: Creso Pilot logic (queue, provider fallback, state machine, prompt).
- `creso-terminal`: PTY session and VT100 emulation.
- `creso-agents`: agent hub, protocols (ACP/Codex), chat store, profiles, CLI manager, delegated runs. `src/chat_files.rs` is the chat store: one writer, the chat manager, and one file per chat. `src/chat_files/old_folder.rs` reads the folder of 4.6 and earlier, which the app never changes. `src/stored_chat.rs` has the saved chat itself. `src/kept.rs` ends agents and their CLIs together with the program that started them.
- `creso-chats`: the logic that runs agents and chats: registry, turns, queue, permissions and plans, limits, archive, saving. Programs that show chats are its clients (`src/clients.rs`): they send commands and get changes, found by comparing the state with what the client already has. `Host` (`src/context.rs`) provides the state, the clock, and tasks. What only an editor has (open files, dialogs, extensions, history, Pilot) is in `src/host.rs`, where every call says what happens without an editor. Errors and notices are codes in `src/words.rs`, and no logic compares text. The scenarios in `src/scenarios/` play an agent against a clock of their own and run three times: here directly, here through commands and changes, and on GPUI in `creso-ui-agents`. `src/manager.rs` runs all of it as the chat manager, `cresoedit --chat-manager`: one program per user, without a window, for every editor that is open. It goes on without one while an agent works or asks, a message is planned, or the phone is to stay reachable (`src/manager/reasons.rs`), and hands over to a newer version as soon as nothing works. It also serves the phones (`src/phone.rs`), answers the built-in MCP server (`src/tools.rs`), records the local history of projects without an editor (`src/history.rs`), and keeps the computer awake. What only an editor can answer says so when there is none and never waits for one. `src/clients/computers.rs` serves CresoEdit on other computers: it decides what they may do and see (`computers/allowed.rs`), and everything they send passes it. `tests/manager.rs` kills real managers at random moments: what an editor was told is saved must be there afterwards, once.
- `creso-chats-client`: what a program needs to show chats that other code runs. `protocol/` has the commands, answers, and changes: plain data, each kind with a JSON example (`src/protocol/examples/`, write them again with `CRESO_UPDATE_PROTOCOL=1 cargo test -p creso-chats-client protocol`). `copy/` has the copy that views read. What the user just did shows in it at once (`copy/predict.rs`) and is taken back when the logic refuses. `connection.rs` and `line.rs` carry both through the connection of `creso-manager`. `computers/` connects to CresoEdit on another computer and keeps the list and the access tokens; `away.rs` has the paths of its projects (`computer://<id>/<path there>`), which never reach the file system here.
- `creso-manager`: the connection to the chat manager: finding it, starting it exactly once, messages, handover to a newer version, the end of the user's session, and programs that end with it. It knows nothing about chats. Its tests run real processes of `probe/main.rs`.
- `creso-i18n`: every interface text (`locales/<language>/<area>.toml`); used by the UI crates only.
- `creso-extensions`: native extensions and catalog. `creso-extension-api`: the extension SDK (feature `files`: the crash-safe save, which `creso-core` uses too; feature `testing`: a host for tests of extensions), published on crates.io with its own version under `MIT OR Apache-2.0` (every other crate stays `publish = false` and GPL). [`skills/cresoedit-extension/SKILL.md`](skills/cresoedit-extension/SKILL.md) tells coding agents of other developers how to use the SDK (the website serves it as `/extension-skill.md`): keep it right when the SDK, the template, or the packager changes. Its `examples/` are also the extensions this repository tests with: extend one of them before you add another. An example with tests needs `test = true` in `Cargo.toml`.
- `creso-speech`: Whisper models and offline transcription (FFI only here).
- `creso-live`: Live calls of the phone app (a call is a client of an existing chat: it sends normal messages and speaks the replies), reading replies aloud, the voice program `cresoedit-voice`.
- `creso-remote`: Remote Companion server (`/api/v1` REST + WebSocket, pairing; a browser only gets the page in `src/page/`). API changes re-record `crates/creso-remote/tests/api-fixtures/`, which the phone app's tests read. `src/push/` encrypts notifications for phones whose app is closed and hands them to our push server; what there is to tell is found in `src/state/push.rs`. CresoEdit on another computer uses `/api/computer/v1/ws` (`src/computer.rs`), which has a version of its own and leaves `/api/v1` alone.
- `creso-smart`: Smart Connect ([docs/smart-connect.md](docs/smart-connect.md)), a beta that is off until the user turns it on: an encrypted line between paired devices in different networks (iroh), invitations, and tickets for our relay. The feature `smart-connect` of `creso-app` and `creso-cli` compiles it in and is on by default. Code that uses it must build without warnings with and without the feature.
- `creso-media`: video playback through the system `ffmpeg`/`ffprobe`; no codecs in the binary.
- `creso-ssh`: remote projects (`ssh://host/path`). Other crates route remote paths through its connection registry and never fall back to local execution.
- `creso-setup`: per-user Windows setup program; touches only files and registry entries its install record names.
- `creso-update`: in-app updates of the Linux packages and of the `cresocli` command (macOS app updates: Sparkle in `creso-ui`).

UI and programs:
- `creso-ui`: GPU UI on `creso-kit`, window and workspace. `creso-ui-*`: shared UI helpers, agents, chat panel, extensions, Git, Pilot, terminal.
- `creso-ui-agents`: connects the editor to the chat manager. `src/link.rs` starts it, starts it again after a crash, and says again what this editor shows. `src/about.rs` tells it what it needs from the editor (settings, environment variables per project, MCP servers, SSH connections), `src/editor.rs` answers its questions, `src/wording.rs` words its codes, and `src/chats.rs` is what the other UI crates use: they read the copy and send commands. `src/away.rs` does the same for the chats of other computers; `chats::at` tells what is known about the computer a project is on. Only its tests run `creso-chats` inside the editor (`src/here.rs`, feature `test-support`); `scripts/check-workspace-structure.py` keeps every other view crate away from it.
- `creso-ui-chat`: the chat panel. Its logic is written on `Chat`, which is any workspace that implements `ChatHost` (`src/host.rs`): what the chat needs from the window becomes a method there, never the workspace itself. `creso-ui/src/chat_host.rs` implements it, and the rest of `creso-ui` reaches the chat through `chat()` and `with_chat()`.
- `creso-cli`: agent chat in the terminal (binary `cresocli`); never depends on `creso-kit*` or `creso-ui*`. It is a client of the chat manager like the editor and never runs an agent itself: `src/client.rs` holds the copy, the connection, and what the user wants, and both the terminal UI (`src/tui/`) and plain text (`src/session.rs`) show it. It contains the manager too (`cresocli --chat-manager`, `src/manager.rs`), so it works without the editor. `src/remote.rs` is `cresocli remote`: it turns the Remote Companion on in the settings, tells the manager with `PhoneCommand::Follow`, and shows the code for a phone. `src/place.rs` finds the project of a chat. `tests/programs.rs` runs real programs with a scripted agent.
- `creso-app`: thin binary entrypoint (`cresoedit`): the editor, or with `--chat-manager` the chat manager.

UI kit (`kit/`, crates `creso-kit*`): engine, platform layers, renderers, controls, editor, and icons, grown out of GPUI, GPUI Fast, and GPUI Kit. Read [`kit/README.md`](kit/README.md) before you change it. It is normal code of this repository, with these differences:
- It knows nothing about the app: no dependency on another crate of ours, no app names, paths, or terms. `scripts/check-kit.py` (part of `check.sh`) enforces it. The app imports `creso_kit`, and `creso_kit_linux` where it needs the Linux layer itself.
- §2 and the limits on inline tests do not apply: it has lint rules of its own and needs `unsafe`. New code still avoids panics and dropped errors. Its files over 800 lines are on the size allowlist and may only shrink.
- A file that came from upstream carries a notice once it is changed; [`kit/ORIGIN.md`](kit/ORIGIN.md) has the text, the origin and version of every part, and how to take over an upstream fix.

Outside the Cargo workspace:
- `mobile/`: phone app (Kotlin, Compose Multiplatform), its own Gradle project that `check.sh` never builds (CI does). Read `mobile/README.md` first. Its license has additional permissions (`mobile/LICENSE`): do not copy outside contributions from the rest of the repository into it without their authors' consent.
- `push/`: the push server of the phone app, a small Cloudflare Worker in JavaScript without dependencies. It passes encrypted notifications from `crates/creso-remote/src/push/` on to Google and Apple. Read `push/README.md` first. `npm test` there (CI: `push.yml`); `check.sh` never runs it. Only the maintainer deploys it, and its keys exist only there.
- `smart-relay/`: the relay of Smart Connect at `relay.creso.dev`, a Cloudflare Worker of its own. Released apps use it, so its tickets, its protocol, and its address stay compatible with them. Read `smart-relay/README.md` first. `npm test` there (CI: `smart-relay.yml`); `check.sh` never runs it. Deploy it only when the user asks for it. `mobile/smart-connect/` is the native library of the Android app for it, a Cargo project of its own that needs `unsafe` for JNI.
- `vendor/`: upstream crates we patch (`[patch.crates-io]`), at the moment none. Read `vendor/README.md` before touching them; keep changes minimal, marked, and listed there.

## 1. Architecture
- **100% native Rust + GPUI (`creso-kit`)** — never introduce browser, WebView, Electron, or JS application logic. The one exception is the phone app in `mobile/`: Kotlin with Compose Multiplatform, native as well and without a WebView.
- **Strict crate boundaries**:
  - Library crates (list above) must **never** depend on `creso-kit*`.
  - UI code lives in `creso-ui` and `creso-ui-*`. Subsystem crates receive workspace services through host interfaces and never depend on `creso-ui`.
- **Views talk to the chat logic only through commands and changes**, as if it ran in another process:
  - Name a chat by project and `chat_id`, or by its `ChatKey` in the copy. `local_id` stays inside `creso-chats`.
  - A new thing the user can do is a `ChatAction` or `Command`, handled in `creso-chats/src/clients/`, with an answer that says whether it was done. Join small steps that belong together into one. If the user expects to see it at once, predict it in `copy/predict.rs`.
  - New data for views goes into `ChatInfo` or a change and must be complete without shared pointers. An `Arc` may only save a comparison or a copy.
  - Send only what changed, never on a timer, and keep nothing for a slow client without a limit. Keys and environment variables get a `Debug` that hides them.
- **No blocking work on the UI thread**: file I/O, directory walks, Git calls, Tree-sitter init, and subprocesses always run asynchronously on the background executor.
  - Enforced in `creso-ui` by `crates/creso-ui/clippy.toml` (`disallowed-methods`: `std::fs`, `Path::exists/is_file/is_dir/canonicalize/…`, `thread::sleep`, waiting on subprocesses). Code that really runs off the UI thread opts out as narrowly as possible (on the `async move` block or a background-only helper) with `#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]`.
  - Remaining UI-thread exceptions use `reason = "legacy UI-thread I/O: …"`. Their count is ratcheted in `check.sh` (`legacy_ui_io_limit`): never add one; lower the limit when you remove one.
  - `crates/creso-ui/clippy.toml` replaces the workspace `clippy.toml` for that crate; keep shared settings (e.g. `doc-valid-idents`) identical — `check.sh` verifies it.
- **Interface texts live in `crates/creso-i18n/locales/en`**, not in code: look them up with `tr!` / `tr_n!` ([docs/translating.md](docs/translating.md)). Add or change the translation in every other language folder (`zh-CN`, terms in its `GLOSSARY.md`) in the same change. Prompts and answers for agents, GitHub texts, logs, and identifiers stay English literals. `scripts/check-ui-texts.py` (part of `check.sh`) rejects new literals.
- **No OS system modals**: confirmations, notices, and choices are themed in-app dialogs (`crate::modals::ConfirmDialog` in `creso-ui`, or `window.open_dialog` for custom content), never `Window::prompt` alert sheets. Clippy and `check.sh` reject them. Native file and folder pickers (`prompt_for_paths`, `prompt_for_new_path`) stay allowed.

## 2. Forbidden shortcuts ("no cheating")
- **No `unsafe`** (`unsafe_code = "forbid"` in the workspace; only `kit/` has its own rules).
- **No `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, `unimplemented!()`, or `dbg!()`** in production code. Propagate errors with `Result<T, E>` (`thiserror` in library crates; `anyhow` only in `creso-app`).
- **No `#[allow(...)]`** to silence warnings. If a lint exception is truly unavoidable, use `#[expect(lint_name, reason = "clear justification")]`.
- **No unchecked slice indexing (`slice[i]`)** — use `.get(i)` or iterators.
- **No `println!`/`eprintln!`** — use `tracing::{info, warn, error, debug, trace}`.
- **No silently dropped errors:** a fallback is right when the program goes on correctly without the result (a view that is gone, a file that may be missing). Otherwise pass the error on, show it when the user would see something wrong or incomplete or their action did not happen, or log its cause (`.inspect_err(…)` before `.ok()`), once and never per frame or timer tick. No fallback for what cannot happen. `scripts/check-dropped-errors.py` (part of `check.sh`) counts dropped errors of risky calls; the count may only fall.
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

### 3.2 Retained rendering
The engine (`creso-kit-engine`) reuses a view from the last frame unless something it read changed. These rules keep views reusable:
- **What a view reads in `render` is its dependency.** Reading an entity (`read`, `update`) or a global (`global`, `try_global`) rebuilds the view when that entity is notified or the global is updated. Reading `CresoWorkspace` in a child view's `render` rebuilds it on every workspace notify. Prefer state in the child's own entity, pushed models (`set_model` + `cx.notify()` only on change), and reading the workspace in event handlers, which records nothing.
- **Any `update_global`/`global_mut` counts as a change**, even when the value stays the same. Compare first and mutate only when the value differs, especially in code that runs per frame.
- **Do not `update` entities while drawing** (in `render`, row builders, element callbacks) unless the entity is the view being built. An update while the window draws counts as a write, and every other subtree that read the entity is rebuilt. Use `read` where no `Context<T>` is needed, and build listeners from a `WeakEntity` instead of `cx.listener`.
- **Mutations in a render without `cx.notify()` are invisible to retained views** that were not rebuilt in that frame. Notify when render-time state changes what other views show.
- **`.cached(style)` needs a definite slot:** use it when the outer size is known from the style (fixed width/height or `flex_1` in a sized parent). The cached view's root must fill the slot itself (`size_full()`/`w_full()`). Under a cached ancestor, a dirty child view must also be cached, or the ancestor is rebuilt instead of spliced.
- **A `list`/`uniform_list` only reuses its painted rows** while the view that renders it is notified by nothing but the scroll. Keep timers, inputs, and other changing state out of that view (see `conversation/timeline.rs`, `ElapsedClock` in `surface.rs` of `creso-ui-chat`).
- **Measure with real events:** a frame drawn after `Window::refresh()` bypasses all retained views and scroll layers. Count renders with `RUST_LOG=creso_render=trace` in debug builds (`docs/performance.md`).

### 3.3 New features: free when unused, configurable
The last releases were spent on performance. A new feature must not give any of it back.
- **Unused means free.** A feature that is turned off, hidden, or not in use does no work: no timers, no subscriptions that fire on edits or scrolls, no reads in `render`, no per-frame computation, no eager loading. It is not enough to hide the result.
- **Per-keystroke and per-frame work** (editor drawing, gutter, overlays, scrolling, typing) is limited to the visible viewport and skipped by a cheap revision check when nothing changed.
- **Render counts are guarded.** `./scripts/perf-check.sh` (part of `check.sh`) replays typing, cursor, and scroll scenarios in a headless workspace and compares the renders per view with `crates/creso-ui/perf-baseline.json` (on Linux: `perf-baseline-linux.json`, on Windows: `perf-baseline-windows.json`). More renders than the baseline fails the check: find the extra notify or render-time read instead of raising the number. When renders drop, lock in the gain with `./scripts/perf-check.sh --update`. Add a scenario to `crates/creso-ui/src/perf_harness/scenarios.rs` when a feature adds work to a path the existing scenarios do not cover. Put the counts in the PR or the final report. Explain any baseline increase in the PR.
- **Settings by default.** Add a setting (Settings modal and config) when a feature has an ongoing cost, changes how the editor looks or behaves, or reasonable users could want it off. When in doubt, add the setting. New behavior that costs something or changes what existing users see starts disabled unless the issue says otherwise.
- **Pick the faster design** when two designs give the same result, without asking. Do not trade away features to get it.

### 3.4 Code for old versions
[docs/compatibility.md](docs/compatibility.md) says what must keep working (saved chats, the phone API, extensions, and updates from the previous major version) and lists all code that handles something old, with the moment it can go. Read it before you change a saved format, a protocol, or a path. Add a row in the same change that adds such code, and delete it with the code. What the file does not promise needs no code for old versions.

## 4. Testing (required)
- **Library crates:** Every change to non-trivial logic ships new or extended unit tests. Without tests, the task is not done.
- **Data-structure-heavy code** (rope buffer, cursor, undo/redo, layout, diff/hunk logic, index/search) also uses property tests (`proptest`) where it pays off.
- **`creso-ui`:** No requirement for view/GPUI widget tests. Once behavior goes beyond rendering (sorting, filtering, state machines, path logic, formatting), move it into a testable module — with tests.
- **No coverage percentage mandate.** The bar is: new/changed logic is covered by targeted tests, not a global quota.
- **Worth a test:** behavior that can break and that somebody would notice, above all error paths, saving and undo, security, protocols, saved formats, and every fixed bug. Break the code once on purpose: if the test still passes, it checks nothing.
- **Not worth a test:** a repeated constant, what the compiler already guarantees, a second test of behavior another test covers, and assertions that cannot fail. Put many near-equal cases into one table whose failure message names the case, and repeated setup into a shared helper. Remove a test only for one of these reasons, never because it is in the way.
- **Time in tests:** a test must pass on a busy machine. Use a clock of its own where the code takes one (`cx.executor().advance_clock`, the scenarios of `creso-chats`). Where a test starts real programs or threads, wait for the event itself, never for a fixed time, and give up after 60 seconds: macOS may hold up the start of a program for many seconds, and a long limit costs nothing while the test passes. Do not assert that something was fast. Prove it by what happened: a result only the quick way gives, or an alternative that would take far longer (a helper that sleeps 60 seconds, a limit of 30). Speed is measured in `./scripts/perf-check.sh --speed` and the benchmarks, not in tests.
- In `#[cfg(test)]` modules, `#[expect(clippy::unwrap_used, reason = "...")]` is allowed as an exception; prefer `?`-style tests (`fn test() -> Result<(), Box<dyn Error>>`).

## 5. Definition of done
A task is complete only when:
1. **Checks:** `./scripts/check.sh --changed` (or `--small`, see below) passes with 0 warnings for your own changes (§5.1).
2. **Tests:** §4 is met for the changed logic.
3. **Changelog:** user-visible changes get a short English bullet under **Unreleased** in [CHANGELOG.md](CHANGELOG.md) (phone app: [mobile/CHANGELOG.md](mobile/CHANGELOG.md)) in the same session: what the user notices, not implementation detail. Skip refactors, internal cleanups, and agent-only docs. Do not invent a version heading.
   **Credit outside reporters:** when the change comes from an issue or PR by someone other than the maintainer (`bwfront`) or a bot (`gh issue view <n> --json author`), end the bullet with `Thanks @<login> for reporting (#<issue>).` or, for a PR, `Thanks @<login> for the contribution (#<pr>).`
4. **User documentation:** user-visible changes, including removed features, update [`docs/user/`](docs/user/README.md) in the same change; agents in CresoEdit chats answer from these files. Tests fail when a `config.toml` key has no row in `docs/user/settings.md` or the shortcut tables are stale (regenerate: `CRESO_UPDATE_DOCS=1 cargo test -p creso-ui-shared shortcut_docs`). The website builds several pages from [`docs/website.md`](docs/website.md): keep its topics accurate too (above all supported agents and network connections). The README stays short and links to the website; do not add details there.
5. **Feature list:** a new setting, shortcut, command, menu item, or `docs/user/` section gets a row in [docs/kit/features.md](docs/kit/features.md) with how to check it. `scripts/check-features.py` (part of `check.sh`) names what is missing; `--update` rewrites the table of kit parts after a change of what the UI imports.

**Which check:**
- **Before a merge or a push to `main`:** `./scripts/check.sh --changed` once, on the final state. It covers the changed packages and everything that depends on them. While working, run only the tests of what you are changing (`cargo nextest run -p <package> <name>`).
- **The full check** (`./scripts/check.sh`) is not yours to run or wait for: CI runs it on `main` after every push (Linux and macOS; Windows and the speed measurement at night) and before a release. Run it yourself only when the user asks, or when you change the check itself.
- **`main` is red:** CI opens an issue labeled `main-red` with the failed tests and closes it when they pass again. If your change caused it, fix it first, before other work. Do not start a run again and hope: a test that fails only sometimes has a cause too.
- **After a failure:** one run reports every failed step, so fix all of them before you run anything again. While fixing, repeat only what failed: the printed command for the failed tests, or that one step. Then run the check once more. Never start it to see whether a single fix worked.
- **Small changes:** `./scripts/check.sh --small` is enough when all of this holds: the change stays inside one package and does not touch manifests, `kit/`, `vendor/`, or the extension SDK; no public item that other crates use changes its signature or meaning; and it is easy to oversee (a text, an icon, a color, a list entry, a fix in one function with its tests). Never for concurrency, file writes and other data-loss risks, security, protocols, or saved formats.
- **No code, no checks:** Markdown and the changelog need no `check.sh` run. Code is everything that is built, run, or read by the app: Rust, scripts, workflows, manifests, assets, and configuration.

Read the end of the output: only a final line that ends with `CHECKS PASSED.` means green. Output-filtering command wrappers can swallow compiler errors, so run `check.sh`/`cargo` unfiltered (e.g. `rtk proxy ./scripts/check.sh`). Missing tools: `cargo install --locked cargo-deny --version 0.22.2` and `cargo install --locked cargo-nextest`.

### 5.1 Own failures only (multi-agent)
Before editing files in a shared checkout, or when `check.sh` / Clippy reports failures outside your changes, call `list_active_agents` on the built-in `cresoedit` MCP server to see which other agents are working in this repository and on which files.

- **Fix** diagnostics caused by *this* session's edits (or when no other agent is touching those files and the user asks to fix them).
- **Leave alone** files or unrelated failures owned by another active agent — report them briefly and consider your change done once your own edits are clean.
- **Fallback (started outside CresoEdit, without the `cresoedit` MCP server):** do not fix pre-existing or unrelated failures outside your assigned task unless the user explicitly asks.

## 6. Builds and releases

### 6.1 Test builds yes, releases no
**Build and run the app to check your own change**, without asking: debug builds with a throwaway config/data dir, or, when the change is about packaging, startup, or bundled resources, a release bundle (`CRESO_BUNDLE_DIR="$PWD/target/agent-bundle/CresoEdit.app" ./scripts/bundle-macos.sh` on macOS, `./scripts/package-linux.sh` into `target/` on Linux).

A debug build (any build with debug assertions) keeps data, state, caches, and sockets in `cresoedit-dev` next to the `cresoedit` folders of the installed app, also inside a throwaway folder, and `cresoedit` names the folders in its log at the start (level `info`). It leaves the launcher icon of the installed app alone. **It shares the settings folder with the installed app**, so still give it a throwaway config. `crates/creso-core/src/paths/own.rs` alone decides this: other crates ask `creso_core::paths` and never build such a path.

**Never without an explicit allow from the user in the current session:** signing with a real identity, notarizing, DMG/Sparkle artefacts, GitHub releases, publishing a feed, or anything else that ships a build to users. Never write to `dist/` (the user's own app lives there) or to `/Applications`, and never run `scripts/install-macos.sh` (it signs and replaces the user's installed app).

**Clean up before you finish, also on failure:** quit every app instance you started, and delete `target/agent-bundle/` and any package you produced.

### 6.2 Shared `target/` and prune
A full `target/` is multi-GB, and duplicates have filled the disk before.
- Use the default `<repo>/target` for every build. In a git worktree, point `CARGO_TARGET_DIR` at the **main checkout's** `target/`.
- Create another build directory only when isolation is truly required, and delete it afterwards (also on failure), once no other `cargo`/`rustc` process uses it. Leave no abandoned worktrees behind.
- **Creso Pilot runs:** keep the `CARGO_TARGET_DIR` the run was started with (`target/pilot-<slot>`). When `CRESO_PILOT_GATE` is set, run `check.sh` and other workspace-wide builds or tests through it (`"$CRESO_PILOT_GATE" ./scripts/check.sh`), so parallel runs do not overload the machine.
- `check.sh` prunes at the end. Run `./scripts/prune-build-artifacts.sh` yourself when the disk is tight, and with `--release` after a release build.

### 6.3 Releases
When the user asks for a release, that authorizes every step of the [release checklist](docs/releasing.md#release-checklist), including signing and notarizing through the workflows. Do all of them yourself, watch the workflows until they are green, and fix what fails. Do not hand steps or manual tests to the user; ask only for what nobody else can give (a password or Keychain prompt on the Mac, the `crates-io` approval).

**Not part of a release:** uploading or submitting anything in the Play Console, and sending the iPhone app to Apple (`scripts/ios-release.sh upload`, reviews). The user allows each separately, per version.

## 7. GitHub issues
**Before you write or implement a GitHub issue** (unattended, for example a Creso Pilot run, or because the user asked in a chat: "work on #12", `/work-issue 12`, `/issue`), read [docs/issue-work.md](docs/issue-work.md) (§7.1–§7.3) completely and follow it. It covers labels, the `platform:` rule, the workflow from branch to PR, and when to merge.

Unattended runs never push to `main` directly and never sign, release, or publish builds. In a chat, ask product questions directly instead of labeling the issue `agent:blocked`, and follow the user when they ask for something different (for example committing straight to `main`). Work that is not tied to an issue follows the Git rules below.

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
