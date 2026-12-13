# Build a Rust extension

A native extension is a ZIP containing `extension.toml` and an executable named `plugin`. One package can expose commands, clickable status buttons and a searchable sidebar of virtual text documents. You can change their behavior by replacing the ZIP, keeping the same editor build.

**Trust only software you would run yourself.** CresoEdit runs native extensions as your OS user. Selection permissions control what the editor sends and accepts over the protocol. A native executable can independently access files and the network. The separate [WebAssembly command API](../extensions/README.md) remains available for sandboxed commands.

## Try Text Tools

Run these commands from the CresoEdit repository on the platform you want to use.

```sh
cargo build --locked -p creso-extension-api --example text_tools
cargo test --locked -p creso-extension-api --example text_tools
python3 scripts/package-addon.py \
  crates/creso-extension-api/examples/text_tools/extension.toml \
  target/addons --native target/debug/examples/text_tools
```

Open **Extensions → Install Trusted Native ZIP…** and choose the generated ZIP. The editor displays its name and commands without running the executable.

1. Select the three words `Hello Rust world` in a text editor. Click **Count words** in the status bar. The button changes to **3 words**.
2. Open Quick Open and type `>Text Tools`. Run **Uppercase Selection**. Undo restores the original text.
3. Open **Text Tools** in the sidebar. Search for `guide` and open **Text Tools Guide**. The example returns a bundled Markdown page and rejects saves with an explanation.
4. Disable the package in Extensions. Its commands, button and sidebar entry disappear. Re-enable it to restore them.

See the [manifest](../crates/creso-extension-api/examples/text_tools/extension.toml) and the [whole implementation](../crates/creso-extension-api/examples/text_tools/main.rs).

## Build in a separate repository

Start with `cargo new my-extension` outside the editor workspace. Put this entry under `[dependencies]` in the new project's `Cargo.toml`, pointing at a checkout with the API. The SDK depends on Serde and serde_json. It has no GUI dependency.

```toml
creso-extension-api = { path = "../cresoedit/crates/creso-extension-api" }
```

Create `extension.toml` next to `Cargo.toml`.

```toml
id = "your-name.reverse"
name = "Reverse"
description = "Reverse the order of the selected lines."
kind = "extension"
version = "1.0.0"
api_version = 1
platform = "linux-x86_64"

[[commands]]
id = "reverse-lines"
label = "Reverse Selected Lines"
access = "edit-selection"
```

Put this in `src/main.rs`.

```rust
use creso_extension_api::extension::{self, Effect, Event};

fn main() -> std::io::Result<()> {
    extension::run(|event| match event {
        Event::Command { id, selection: Some(input) } if id == "reverse-lines" => {
            let mut lines = input.text.lines().rev().collect::<Vec<_>>().join("\n");
            if input.text.ends_with('\n') {
                lines.push('\n');
            }
            Effect::ReplaceSelection { text: lines }
        }
        _ => Effect::Error { message: "Expected a line selection".into() },
    })
}
```

Build and package it from the new project directory. The packager needs Python 3.11 or newer and fills in the build machine's OS and CPU. Build separately on each target platform. Keep both the executable and ZIP within 32 MiB.

```sh
cargo build
python3 ../cresoedit/scripts/package-addon.py extension.toml packages --native target/debug/my-extension
```

Use a publisher-qualified package ID and short local command IDs. Each segment uses lowercase ASCII letters, digits or hyphens. To try an update, change the Rust handler, increase the package version and install the new ZIP.

## Protocol v1

The host reads the manifest during discovery and extracts the executable on first use. A user action starts a process on a background executor with a cleared environment. Each invocation receives one versioned JSON envelope on stdin, replies on stdout and exits. The [SDK](../crates/creso-extension-api/src/extension.rs) handles this exchange. Keep logs off stdout. Each action has a 10-second timeout. Encoded requests and responses are limited to 16 MiB each. Store durable state explicitly if needed. No process state carries over between requests.

### Commands and status buttons

Declare up to 32 unique `[[commands]]`. Choose access per command. Leave the top-level `editor_access` unset.

| Command field | Data sent | Allowed result |
|---|---|---|
| Omit `access` or use `"none"` | Local command ID | No change, message or error |
| `access = "read-selection"` | ID, language key and selection | Same as above |
| `access = "edit-selection"` | ID, language key and selection | Also replace the captured selection |
| Add `status_label = "Count words"` to any command | Same as invoking that command from Quick Open | Also change its own button label |

A selection can contain up to 32 KiB of UTF-8. An empty selection represents the insertion point. Replacements can contain up to 256 KiB. The host checks the original editor and document revision before applying one undoable edit. It discards command results after a package reload. Each package handles one command at a time per window. Messages and errors are limited to 4096 bytes.

The initial button label comes from the manifest. `Effect::Status` updates it until the inventory reloads. Labels must be nonempty single lines of at most 48 UTF-8 bytes. The host draws the button. Typing, scrolling and rendering never invoke the extension.

### Virtual documents

Set `document_search = "Search notes…"` above the first command in the manifest to enable a document sidebar. A sidebar-only package can omit commands. Handle `Event::Documents` with the [document protocol types](../crates/creso-extension-api/src/protocol.rs).

| Request | Expected result inside `Effect::Documents` |
|---|---|
| `Action::List` | `Response::List` with at most 256 items per page, unique stable IDs, folder or document kinds and `has_more`. Page numbering starts at 1. |
| `Action::Open` | `Response::Document` with a title, language extension such as `md`, text and an opaque revision. |
| `Action::Save` | Check the revision, persist the text, then return `Response::Saved` with the new revision. Return `Effect::Error` on a conflict. |

IDs, item labels, titles, language keys and revisions must be nonempty single lines of at most 1024 UTF-8 bytes. A package receives no stored credentials through this API.

## Scope

Version 1 handles discrete requests and whole virtual text documents. It has no persistent subscriptions, custom binary or grid editors, or agent transports. These require additional host interfaces. The editor owns UI rendering, focus, document revisions and undo. Extensions supply behavior and data through typed operations.
