# AGENTS.md — CresoEdit

Canonical agent context and quality rules for every code change.

`cresohq/cresoedit` starts at `v1.0.0` with a clean history. No big-bang rewrites — keep splitting large files intentionally (§3).

## Remotes
- App: [`cresohq/cresoedit`](https://github.com/cresohq/cresoedit)
- Extensions & catalog: [`cresohq/cresoedit-addons`](https://github.com/cresohq/cresoedit-addons)

Owner constant in code: `GITHUB_OWNER` in `crates/creso-extensions/src/addons/catalog.rs` (`cresohq`). Scripts and workflows must mirror the same value.

## Workspace overview
- `creso-core`: Pure Rust editor and domain logic (no UI dependencies).
- `creso-projects`: Project manager, file-tree indexer, quick-open search, and file watcher.
- `creso-git`: Git engine (status, diffs, branches, stage/commit/push/pull, worktrees, gutter markers).
- `creso-github`: GitHub through the `gh` CLI (detection, pull requests, issues); parsing only, no own API client.
- `creso-history`: Local file history (every version of project files seen on disk, restoring earlier versions, undoing one agent turn's file changes with a three-way merge).
- `creso-pilot`: Creso Pilot logic without UI (queue, provider fallback, state machine, workflow prompt, per-project storage).
- `creso-terminal`: PTY session and VT100 emulation.
- `creso-agents`: Agent hub, protocols (ACP/Codex), chat store, profiles, CLI manager.
- `creso-extensions` / `creso-extension-api`: Native extensions, catalog, color API.
- `creso-speech`: Local Whisper models (download/cache) and offline transcription (FFI only here).
- `creso-remote`: Remote Companion server (versioned `/api/v1` REST + WebSocket API, pairing and auth, embedded mobile PWA).
- `creso-media`: Local video playback through the system `ffmpeg`/`ffprobe` (probing, frame and PCM decoding, playback clock, `rodio` output); no codecs in the binary.
- `creso-ssh`: Remote SSH projects (OpenSSH connection multiplexing, remote paths `ssh://host/path`, file reads and atomic saves, listing, search, the optional watch helper, askpass prompts). Other crates route remote paths through its connection registry and never fall back to local execution.
- `creso-update`: In-app updates for the Linux packages (GitHub release lookup, checksum, replacing the AppImage / `.tar.gz` install, `.deb` download). macOS updates stay with Sparkle in `creso-ui`.
- `creso-ui`: Native GPU UI on `gpui-kit` (GPUI).
- `creso-app`: Thin binary entrypoint (`cresoedit`).
- `vendor/`: Patched upstream crates (currently `espeak-rs`, `gpui-base`, `gpui-component`, `gpui-fast`, and `gpui-fast-linux`, via `[patch.crates-io]`). Read `vendor/README.md` before touching them or upgrading `gpui-kit`/`ropey`; keep changes minimal and listed there.

## 1. Architecture
- **100% native Rust + GPUI (`gpui-kit`)** — never introduce browser, WebView, Electron, or JS application logic.
- **Strict crate boundaries**:
  - Library crates (`creso-core`, `creso-projects`, `creso-git`, `creso-github`, `creso-history`, `creso-pilot`, `creso-terminal`, `creso-agents`, `creso-extensions`, `creso-extension-api`, `creso-speech`, `creso-remote`, `creso-media`, `creso-ssh`, `creso-update`) must **never** depend on `gpui` or `gpui-kit`.
  - UI code lives only in `creso-ui`.
  - `creso-app` is a thin binary entrypoint (logging, bootstrap, OS integration).
- **No blocking work on the UI thread**: file I/O, directory walks, Git calls, Tree-sitter init, and subprocesses always run asynchronously on the background executor.
  - Enforced in `creso-ui` by `crates/creso-ui/clippy.toml` (`disallowed-methods`: `std::fs`, `Path::exists/is_file/is_dir/canonicalize/…`, `thread::sleep`, waiting on subprocesses). Code that really runs off the UI thread opts out as narrowly as possible (on the `async move` block or a background-only helper) with `#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]`.
  - Remaining UI-thread exceptions use `reason = "legacy UI-thread I/O: …"`. Their count is ratcheted in `check.sh` (`legacy_ui_io_limit`): never add one; lower the limit when you remove one.
  - `crates/creso-ui/clippy.toml` replaces the workspace `clippy.toml` for that crate; keep shared settings (e.g. `doc-valid-idents`) identical — `check.sh` verifies it.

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
- **Render counts are guarded.** `./scripts/perf-check.sh` (part of `check.sh`) replays typing, cursor, and scroll scenarios in a headless workspace and compares the renders per view with `crates/creso-ui/perf-baseline.json` (on Linux: `perf-baseline-linux.json`, which also counts the window's own title bar). More renders than the baseline fails the check: find the extra notify or render-time read instead of raising the number. When renders drop, lock in the gain with `./scripts/perf-check.sh --update`. Add a scenario to `crates/creso-ui/src/perf_harness/scenarios.rs` when a feature adds work to a path the existing scenarios do not cover. Put the counts in the PR or the final report.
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
1. `./scripts/check.sh` passes with **0 Rust warnings** **for the agent's own changes** (see §5.1):
   - `cargo fmt --all -- --check`
   - `cargo clippy --locked --workspace --all-targets -- -D warnings`
   - Rust tests: `cargo nextest run --locked --workspace` plus the doctests (`cargo test --doc`); without `cargo-nextest`, `cargo test --locked --workspace`
   - `cargo doc --locked --workspace --no-deps --document-private-items` with `RUSTDOCFLAGS="-D warnings"`
   - Render-count check (`./scripts/perf-check.sh`, §3.3)
   - Remote Companion JavaScript tests (`node --test crates/creso-remote/tests/*.test.mjs`; skipped with a warning without `node` locally, required in CI)
   - Anti-shortcut audit, embedded asset budget guard, and file-size guard passed
   - `cargo deny --locked check` passed
2. The testing requirements in §4 are met for the changed logic.
3. **Changelog:** User-visible behavior changes (features, fixes, UX) get a short
   English bullet under **`Unreleased`** in [CHANGELOG.md](CHANGELOG.md) in the
   same session as the code change. Skip pure refactors, internal cleanups, and
   agent-only docs unless they affect users. Match the existing tone (what the
   user notices, not implementation detail). Do not invent a version heading —
   release notes move out of `Unreleased` when a version is cut.

**Quick checks while working:** `./scripts/check.sh --changed` runs the source checks plus Clippy, rustdoc, and tests only for the packages your change touches and every package that depends on them (`scripts/check-scope.py`), and the render-count, JavaScript, and `cargo-deny` checks only when they are affected. Use it during implementation and after review fixes. It ends with `QUICK CHECKS PASSED (not a merge gate …)`: the full `./scripts/check.sh` still has to pass once on the final state.

Read the end of the `check.sh` output: only a final `CHECKS PASSED.` line means green. Output-filtering command wrappers can swallow compiler errors (an empty output is **not** success), so run `check.sh`/`cargo` unfiltered (e.g. `rtk proxy ./scripts/check.sh`).

The size guard warns at 700 lines and enforces an 800-line hard limit (with a shrinking-only ratchet in `scripts/file-size-allowlist.txt`). Release performance budgets can be checked on macOS with `./scripts/bench.sh --check-budgets`. Dependency duplicates are reported as warnings in the CI `deny` job. For local checks, install `cargo-deny` with `cargo install --locked cargo-deny --version 0.22.2` and `cargo-nextest` with `cargo install --locked cargo-nextest` (it runs the test binaries in parallel; `check.sh` falls back to `cargo test` without it).

### 5.1 Own failures only (multi-agent)
Several agents often work in the same checkout at once. **Do not fix Clippy, fmt, test, doc, deny, or other check failures you did not introduce** — another agent is usually already on them, and colliding edits cause thrash and broken diffs.

- **Fix:** diagnostics clearly caused by *this* session's edits (new/changed code, renames, imports you touched).
- **Do not touch:** pre-existing or unrelated failures in files/areas outside the assigned task — even if `check.sh` / Clippy is red because of them.
- **Exception:** only when the user **explicitly** asks you to fix that failure (or to clean the whole workspace / make `check.sh` green end-to-end).
- If the workspace is red only for unrelated reasons: report the unrelated failures briefly, leave those files alone, and treat your own change as done once *your* edits are clean.

## 6. Build / Cargo disk hygiene
A full debug or release `target/` is multi‑GB. Duplicate target trees (extra `CARGO_TARGET_DIR`, agent worktrees each running `cargo`) are what blew past ~90 GB — prevent that; do not rely on later cleanup.

### 6.1 Test builds yes, releases no — and clean up after yourself
**Build and run the app to check your own change.** A test build that you start, use, and then delete saves the user manual testing. This is allowed without asking:
- debug builds (`cargo run`, `target/debug/cresoedit`), also with a throwaway config/data dir
- a release build or app bundle when the change is about packaging, startup, bundled resources, or behavior that only shows in a bundle: `CRESO_BUNDLE_DIR="$PWD/target/agent-bundle/CresoEdit.app" ./scripts/bundle-macos.sh` on macOS, `./scripts/package-linux.sh` into `target/` on Linux

**Never without an explicit allow from the user in the current session:** signing with a real identity, notarizing, DMG/Sparkle artefacts, GitHub releases, publishing a feed, or anything else that ships a build to users. Never write to `dist/` (the user's own app lives there) or to `/Applications`.

**Clean up before you finish, also on failure:** quit every app instance you started, delete `target/agent-bundle/` and any package you produced, and run `./scripts/prune-build-artifacts.sh --release` after a release build. Leave no extra `target` trees behind (§6.2).

### 6.2 Shared `target/` and prune
- Prefer the default workspace `CARGO_TARGET_DIR` (`<repo>/target`); do not invent a new one per test or agent run. Reuse that same dir for successive builds/tests. Exception: `./scripts/agent-queue.sh --workers N` gives each parallel worker a fixed folder `target/worker-<n>`, reused by every later issue of that worker; do not create others.
- If a git worktree is unavoidable, point `CARGO_TARGET_DIR` at the **main checkout’s** `target/` so artefacts are not duplicated.
- Never touch `dist/` (§6.1); bundle into `target/agent-bundle/` instead.
- Only create a temporary build directory when isolation is truly required. Delete every directory **you** created after the run (**including on failure**), but only after confirming no other `cargo`/`rustc` process is using it (e.g. no matching `CARGO_TARGET_DIR` / cwd locks).
- After finishing, remove obsolete test packages and reproducible Cargo intermediates you produced; never leave abandoned worktrees or extra target trees behind.
- **Auto-prune:** `./scripts/prune-build-artifacts.sh` caps `target/debug/incremental` (default 3 GiB), drops `target/doc`, clears Sparkle appcast caches, and removes stale `target/release` (default after 36 h, or immediately with `--release`). `./scripts/check.sh` runs it at the end; a Cursor `stop` hook also runs it. If disk is tight mid-session, run it yourself (add `--release` after a release build).

### 6.3 Announce stable app releases

When publishing an authorized stable CresoEdit app release, post one announcement in GitHub Discussions after the release is public and the download is available. Follow the [release guide](docs/releasing.md#announce-the-release), then [update the website](docs/releasing.md#update-the-website) and recommend whether the release deserves a blog post.

## 7. Autonomous issue work
These rules apply whenever an agent implements a GitHub issue: unattended (for example the overnight queue) or because the user asked in a chat ("work on #12", `/work-issue 12`). In a chat, ask product questions directly instead of labeling the issue `agent:blocked`, and follow the user when they ask for something different (for example committing straight to `main`). Interactive work that is not tied to an issue keeps the Git rules below.

`./scripts/agent-queue.sh` runs the unattended queue: it starts a fresh Claude Code agent per `agent:ready` issue (issues labeled `priority` first, then oldest first) and waits for it to finish before the next one. It skips issues whose `platform:` label names another operating system than the machine it runs on (§7.1). An issue that says `Depends on #N` waits until #N is closed, which happens when its PR is merged. With `--branch <name>`, all issues stack on one integration branch instead (§7.4). Logs go to `target/agent-queue/`.

### 7.1 Issues
- Unattended work starts only from an open issue in `cresohq/cresoedit` with the `agent:ready` label (in a chat, the user's request is enough). The user writes the issue or asks an agent to write it from the [agent task template](.github/ISSUE_TEMPLATE/agent-task.md).
- **Platform label.** An issue labeled `platform:linux` (or `platform:macos`) must be implemented, checked (`./scripts/check.sh`), and tested in the app on a machine that runs that operating system, by an agent running on that machine itself: not through SSH, a VM, or cross-compilation from another machine. On any other machine, do not start it: leave the labels as they are and tell the user (the queue skips it there). Add the label when writing an issue whose acceptance criteria need that OS to build, run, or verify the change.
- **Decide technical questions yourself** (§3.3). **Do not guess on product questions** (scope, naming, defaults the issue does not settle, UI that users will see in a way the issue does not describe). Ask them in an issue comment, replace `agent:ready` with `agent:blocked`, and stop.

**Writing an issue.** When the user asks to turn something into an issue (in any chat, or with `/issue`), or you find out-of-scope work during a task:
1. Search open and closed issues (`gh issue list --state all --search "<keywords>"`). Comment on or update an existing issue instead of opening a duplicate.
2. Read the code involved so the issue names the real files, the current behavior, and the constraints. Do not implement anything.
3. One issue is one feature the user notices, with all its parts as acceptance criteria. Do not split by layer or step (protocol, backend, view, saving, publishing): every issue costs its own `check.sh` run, review, and merge, and every split adds a dependency and merge conflicts. Size is not a reason to split: an agent run takes minutes, not hours. Split only into separate features that each make sense to a user on their own, and write `Depends on #N` where the order matters.
4. Fill in every section of the template and create the issue with `gh issue create --title … --body-file …`. Product decisions the user has not made go under **Open questions**; do not answer them yourself.
5. Add one type label: `bug`, `enhancement`, `performance`, or `documentation`, plus a platform label when the work needs a specific OS (see above). When the user asked for the issue and **Open questions** says `None.`, also add `agent:ready`, unless the user says not to. With open questions, or for out-of-scope issues you open yourself during a task, leave it off.
6. Reply with the issue link and the open questions, if any.

### 7.2 Workflow per issue
1. Replace `agent:ready` with `agent:working`. Create a branch `agent/<issue-number>-<short-slug>` from the latest `origin/main` in a git worktree, with `CARGO_TARGET_DIR` pointing at the main checkout's `target/` (§6.2), or at the folder the queue gives you (`--workers`).
2. Post a short plan as an issue comment: files and modules, approach, settings, expected performance impact.
3. Implement it with tests (§4) and a changelog entry (§5). Stay inside the issue's scope; open a new issue (without `agent:ready`) for anything else you find. Check your work with `./scripts/check.sh --changed` (§5) until it passes.
4. Review your own diff against `origin/main` with a fresh reviewer (the `code-review` skill or a separate review agent). Fix every confirmed finding and run `./scripts/check.sh --changed` again.
5. Commit, then run the full `./scripts/check.sh` **once** until it ends with `CHECKS PASSED.` (fix failures, commit, and rerun). Do not run the full check before the review: it would only have to run again. A branch made from `main` has no "other agent's" failures: if `main` itself is red, comment on the issue, label it `agent:blocked`, and stop.
6. Open a PR titled like a commit and starting with `Closes #<issue>`. The body covers: what changed, new settings and their defaults, performance numbers (§3.3), risk, and the manual test section (§7.3).
7. Do not wait for CI. GitHub's macOS runners are often not assigned for a long time, so the local `./scripts/check.sh` on the final, fully committed branch is the merge gate. CI still runs on the PR for information: if a job has already failed when you look, fix it. Then merge (§7.3).
8. Afterwards, remove the worktree and the local branch. The next issue starts from the new `origin/main`.

Never push to `main` directly in autonomous mode, and never sign, release, or publish builds (§6.1). Test builds are fine and expected (§7.3).

### 7.3 Merge or hand over
**Merge it yourself** (`gh pr merge --squash --delete-branch`) when all of these hold: `check.sh` passed locally on the final commit with no uncommitted changes, no CI job has failed (pending jobs do not block), the review left no open findings, and your own test in the app (below) found nothing open. The user tests merged work on `main`, so a change that still needs a person to try it is merged too, not held back. Exception: Creso Pilot set to "Open a pull request" never merges (its prompt says so); in its "Merge into the base branch" mode CresoEdit merges for you.

**Test it yourself first.** Before you merge or hand anything over, build the app (§6.1), start it with a throwaway config, and walk through the steps a person would: drive it with the `run` skill or computer use, take screenshots, and compare against `main` where behavior should be unchanged. Fix what you find. Write in the PR which steps you checked yourself and how.

**Manual test notes.** For what you could not judge yourself (feel of typing and scrolling, IME, real hardware, other machines, a real update), write a **Manual test** section in the PR with only those remaining steps: numbered, what should happen, and what would show a regression, and add the `needs-manual-test` label to the PR (also when you merge it) so the user knows what to try on `main`. Always write one (after your own test) for changes to:
- how the editor draws text, cursors, or selections, or how it handles keyboard, mouse, IME, or scrolling
- window layout, focus, or keyboard shortcuts
- migration or format changes of user data (config, sessions, chats, local history)
- Git operations that write (commit, push, merge, rebase, discard)
- the updater, Remote Companion pairing or auth, and agent CLI protocols
- any value raised in `crates/creso-ui/perf-baseline.json` or `perf-baseline-linux.json` (explain why in the PR)

**Hand over without merging** only when a gate above fails and you cannot fix it, or the issue says not to merge: add `needs-manual-test`, leave the PR open, and say why in the PR.

If `main` moved after your full check (for example because another agent merged in parallel), rebase onto it before merging. Without conflicts, `./scripts/check.sh --changed` on the rebased branch is enough: it rebuilds and tests your packages and everything that depends on them against the new `main`, and the source checks (size ratchets, audits) always cover the whole repository. After resolving conflicts, run the full `check.sh` again. Push, then merge.

### 7.4 Integration branch (`--branch`)
`./scripts/agent-queue.sh --branch <name>` stacks every issue on one integration branch instead of one PR per issue against `main`. The script creates the branch from `origin/main` if needed and checks it out in the worktree `../cresoedit-wt-<name>`. In this mode §7.4 replaces §7.2 steps 1, 2, 6–8 and §7.3:
- Work in that worktree on that branch only. No own branch, no plan comment, no PR.
- Everything already on the branch counts as your own work: `check.sh` must pass on the whole branch, so fix failures there too (§5.1 does not apply).
- Review your uncommitted diff at medium effort and fix confirmed findings before the full `check.sh` (same order as §7.2: quick checks while working, review, then the full check once).
- Append a section for the issue to `HANDOFF.md` at the branch root: what changed, new settings and defaults, render counts if they changed, risk, and a **Manual test** list (the §7.3 rules for what needs one still apply). The hand-over replaces the `needs-manual-test` PR.
- Make one commit per issue (code and `HANDOFF.md`) whose subject ends with `(#N)` and whose body ends with `Closes #N`. Push it to the integration branch and replace `agent:working` with `agent:integrated`.
- `Depends on #N` is met once #N is integrated on the same branch.

When the user stops the queue, `./scripts/agent-queue.sh --branch <name> --finish` removes `HANDOFF.md` from the branch and opens one PR into `main` whose body is the hand-over plus `Closes #N` lines. The user tests and merges it.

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
