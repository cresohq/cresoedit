# Contributing to CresoEdit

Thanks for helping. Bug reports, focused fixes, and new language packs or extensions are all welcome.

## Before you start

- **Bugs and ideas:** use **Help → Report a Bug…** in CresoEdit. It drafts a report with your versions and optional local diagnostics that you can paste into a new [issue](https://github.com/cresohq/cresoedit/issues). Add steps to reproduce.
- **Security problems:** report them privately as described in [SECURITY.md](SECURITY.md).
- **Larger changes:** open an issue first so we can agree on the approach before you invest time.
- **Language packs and extensions** live in [`cresohq/cresoedit-addons`](https://github.com/cresohq/cresoedit-addons). See the [extension guide](extensions/README.md).

## Set up

Install Xcode Command Line Tools, CMake, and `rustup`. The workspace pins its Rust toolchain in `rust-toolchain.toml`, so `rustup` picks the right version automatically.

```bash
git clone https://github.com/cresohq/cresoedit.git
cd cresoedit
cargo run --locked -p creso-app
cargo install --locked cargo-deny --version 0.22.2
```

## Workspace layout

| Crate | Responsibility |
| --- | --- |
| `creso-core` | Editor and domain logic without UI dependencies |
| `creso-projects` | Projects, file-tree index, Quick Open search, file watcher |
| `creso-git` | Git status, diffs, branches, stage/commit/push/pull, gutter markers |
| `creso-terminal` | PTY sessions and VT100 emulation |
| `creso-agents` | Agent hub, ACP/Codex protocols, chats, profiles, CLI manager |
| `creso-extensions`, `creso-extension-api` | Extensions, signed catalog, editor API |
| `creso-speech` | Whisper dictation and Piper read-aloud |
| `creso-remote` | Remote Companion server and embedded web app |
| `creso-history` | Local file history |
| `creso-ui` | Native GPU UI on GPUI (`gpui-kit`) |
| `creso-app` | Thin binary entrypoint |

Only `creso-ui` may depend on GPUI. Keep logic in library crates or in small, GPUI-free modules inside `creso-ui` so it can be unit-tested.

## Ground rules

The complete rules are in [AGENTS.md](AGENTS.md). In short:

- **Native only.** No WebView, Electron, or JavaScript application logic.
- **Never block the UI thread.** File I/O, directory walks, Git, and subprocesses run on the background executor.
- **No shortcuts.** No `unsafe`, `unwrap`/`expect`/`panic!`, unchecked indexing, `println!`, or `#[allow(...)]`. Use `Result` and `tracing`.
- **Small files.** Source files stay under 800 lines. Large test suites go in a sibling `tests.rs`.
- **Tests.** New or changed logic ships with unit tests (and property tests for data-structure-heavy code).
- **Changelog.** User-visible changes get a short bullet under **Unreleased** in [CHANGELOG.md](CHANGELOG.md).

## Before you open a pull request

```bash
./scripts/check.sh
```

It runs `rustfmt`, Clippy with `-D warnings`, the test suite, rustdoc, `cargo deny`, the Remote Companion JavaScript tests (`node --test`, skipped with a warning when Node is not installed), and the file-size, asset, and anti-shortcut guards. Only a final `CHECKS PASSED.` line means everything is green.

Keep pull requests focused on one change and describe what a user notices.

## License

By contributing, you agree that your contributions are licensed under the [GNU General Public License v3.0 or later](LICENSE).
