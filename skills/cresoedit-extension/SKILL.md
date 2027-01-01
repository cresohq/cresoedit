---
name: cresoedit-extension
description: Build, test, package, and publish native Rust extensions for the CresoEdit code editor with the creso-extension-api SDK. Use when the user wants a CresoEdit extension, or to add or fix commands, status bar items, sidebar panels, custom editors, linters, formatters, completions, language server bridges, settings, or MCP servers in one.
---

# Build a CresoEdit extension

An extension is a Rust program next to a manifest, `extension.toml`. CresoEdit starts the program and talks to it with JSON lines on stdin and stdout. The program returns data (edits, dialogs, rows, diagnostics) and CresoEdit draws it. There is no UI toolkit, HTML, or JavaScript. You need Rust, not CresoEdit's source code.

You do not know this SDK from training. Take names from the sources below and never guess a type, field, or manifest key.

## Sources

1. **Guide:** <https://raw.githubusercontent.com/cresohq/cresoedit/main/docs/extension-api.md>. It is long. Download it, list its headings with `grep -n '^##'`, and read only the sections you need. Its `cargo … --example` commands need a checkout of CresoEdit; skip them. Features marked **After vX.Y.Z** are not on crates.io yet: do not use them unless the user agrees to a git dependency.
2. **Examples and types of the version you build with:** after the first build, they are in `~/.cargo/registry/src/*/creso-extension-api-<version>/` (`examples/`, `src/`). When the guide and this code differ, the code is right.
3. API reference: <https://docs.rs/creso-extension-api>

## 1. Pick the kind of extension

Use the simplest one that does the job. One package can combine several.

| The user wants | Contribution | Guide section | Example |
| --- | --- | --- | --- |
| Change the selection or document, open a file, ask something | `[[commands]]` | Commands and status buttons, Dialogs | `text_tools` |
| A live status bar item or a tree in the sidebar | `[[views]]`, kind `status` or `tree` | Views | `project_stats` |
| Lists, forms, tables, and details in the sidebar | `[[views]]`, kind `panel` | Panels | `data_browser` |
| Notes or documents from another app or service | `document_search` | Virtual documents | `text_tools` |
| A tab for a file type, shown as a grid | `[[editors]]` | Custom editors | `env_editor`, `byte_editor` |
| The same, sharing text and undo with the text editor | `[[editors]]`, `text_buffer = true` | Text buffer editors | `csv_table` |
| A tab the extension paints itself (images, pages) | `[[editors]]`, `surface = "canvas"` | Canvas editors | `ppm_viewer` |
| Problems, quick fixes, completions, formatting, hints | `[[language_tools]]` | Language tools | `todo_lint` |
| A language server | `[[language_tools]]` | Language tools | `lsp_bridge` |
| Tools for the agents in CresoEdit's chats | `[[mcp_servers]]` | MCP servers | `word_tools` |

If CresoEdit has no contribution for the wish, say so instead of working around it.

**Two kinds of program:**
- Only commands and document sidebars: `extension::run`. A new process handles every event, so nothing stays in memory. Keep state in files or in the token of a dialog.
- Views, editors, or language tools: `session::serve` with a `Service`. One process per window. Its commands arrive in `Service::event` when you also serve `EVENT_CAPABILITY` (guide: "Commands in a session"). To combine a command with one of these, start from the example of the view, editor, or language tool, not from `text_tools`.

## 2. Create the project

Start from the template. It has a manifest, a command, and a workflow that releases packages for every platform.

```sh
git clone --depth 1 --filter=blob:none --sparse https://github.com/cresohq/cresoedit cresoedit-src
git -C cresoedit-src sparse-checkout set crates/creso-extension-api/template
cp -R cresoedit-src/crates/creso-extension-api/template my-extension
rm -rf cresoedit-src
cd my-extension
cargo build
```

`Cargo.lock` now names the SDK version you build with. Set the version of `creso-extension-api` in `Cargo.toml` to it, because the template asks for an older minimum. A session usually also needs `cargo add serde serde_json`.

Then rename it:
- `extension.toml`: `id` (`publisher.name`, lowercase letters, digits, and hyphens), `name`, `description`, `dev_binary`. Ask the user for the publisher name, usually their GitHub account. `creso.*` is reserved.
- `Cargo.toml`: the package `name`, which `dev_binary` has to match.
- `.github/workflows/release.yml` needs no new name: it takes the first `name` in `Cargo.toml`.
- `README.md`: replace the template's text.

## 3. Write it

- **Stdout belongs to the protocol.** Never `println!`. Write logs to stderr; CresoEdit shows them under **Show Log**.
- **Types are `#[non_exhaustive]`.** Build structs with `new` and `with_…`, match variants with `..`, and end every `match` on an SDK enum with a `_` arm.
- **Ranges are UTF-8 byte offsets** on character boundaries, not characters or UTF-16 units. Test with `ä` and emoji.
- **Ask for the least access** a command needs: `read-selection` before `read-document`, and `edit-…` only to change text. Without `access`, a command gets no text.
- **`text = "visible"` is the default of a language tool** and sends only the lines on screen. Use `"full"` to list every problem of a file or to match across lines.
- **The environment is empty.** List what you need, for example `environment = ["HOME", "PATH"]`. Without `PATH`, starting `git` or another program fails.
- **Do not block a session.** Requests are handled one after another. For the network, other programs, or long work use `context.defer()` and a thread, or `Notifier::publish` for problems that come later.
- **Declare `[capabilities]`** honestly: programs, network, other files, and secrets. Users see it before they install.
- **Tokens and passwords** are settings of type `secret`, never files of your own and never in logs.
- **Paths can be `ssh://…`** in remote projects, where the extension cannot read files. Handle that, or hide the view with `when = ["project", "!remote"]`.
- **Saving a user's file:** use the SDK feature `files`, which saves crash-safe.
- Return errors as messages the user understands. A panic stops the session.
- Leave the extension's name out of command labels: CresoEdit shows `<name>: <label>`.
- A shortcut never replaces one that is taken. Add one only when it is worth it.

## 4. Test it

1. Put the logic into plain functions and test them.
2. Test the built program. For `extension::run`, send it one event as CresoEdit does. For a session, use the SDK's test host: `cargo add --dev creso-extension-api --features testing`. `TestEditors` is for editors (guide: "Testing your extension"), `TestSession` for everything else, commands included:

   ```rust
   let session = TestSession::start(
       env!("CARGO_BIN_EXE_my-extension"),
       &[language::CAPABILITY, EVENT_CAPABILITY],
       Settings::new(),
   )?;
   let file = Some(session.new_handle());
   let report: Report = session.call(method::OPENED, file, &opened)?;
   let event = Event::command("count").with_document(document);
   let effect: Effect = session.call(EVENT_CAPABILITY, None, &event)?;
   ```
3. Run `cargo test` and `cargo clippy --all-targets -- -D warnings`.
4. Compare every key and value of `extension.toml` with the guide and with the example's manifest. Nothing outside CresoEdit checks them: the packager accepts misspelled keys. CresoEdit names the wrong field when it loads the folder.
5. Ask the user to try it, because only CresoEdit can show it: **Settings → Extensions → ⋯ → Load Extension Folder…**, choose the folder, and run the command. After every `cargo build`, click **Reload**. Errors are under **Show Log** in its details.

Do not say it works in the editor before the user has seen it there.

## 5. Package and publish

The packager is one script for Python 3.11 or newer. `CRESOEDIT_REF` in the release workflow is the CresoEdit release it comes from. The guide's section "Which SDK version" lists the oldest one that fits your SDK.

```sh
ref=$(sed -n 's/^ *CRESOEDIT_REF: *//p' .github/workflows/release.yml)
curl -fsSLO "https://raw.githubusercontent.com/cresohq/cresoedit/$ref/scripts/package-addon.py"
cargo build --release
python3 package-addon.py extension.toml packages --native target/release/my-extension
```

The user installs the ZIP with **Settings → Extensions → ⋯ → Install Trusted Native ZIP…**. Add `package-addon.py` to `.gitignore`.

For others, ask the user before each step, because it is public:
- **Release:** commit with `Cargo.lock` and a license file, set `version` in `extension.toml`, and push the matching tag. The workflow builds macOS, Linux, and Windows packages. People install them with **Settings → Extensions → ⋯ → Install from URL…**.
- **Catalog:** a pull request on [cresoedit-addons](https://github.com/cresohq/cresoedit-addons) with one file, described in the guide's section "Publish your extension".
