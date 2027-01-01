# creso-extension-api

The SDK for native [CresoEdit](https://github.com/cresohq/cresoedit) extensions.

A CresoEdit extension is a small program next to an `extension.toml` manifest. CresoEdit starts it
when the user runs one of its commands or opens one of its views or editors, and talks to it with
JSON lines on stdin and stdout. The extension never draws anything itself: it returns data
(messages, edits, dialogs, rows, tiles, diagnostics), and CresoEdit draws it in its own theme.
This crate has the types of those messages and the loops that serve them, so an extension is
plain Rust without any UI toolkit.

What an extension can add: commands with shortcuts, dialogs, status bar items, sidebar trees and
panels, custom editor tabs (grids, canvases, text buffers), language tools (diagnostics, Go to
Definition, completions, formatting, decorations), document sidebars, settings, and MCP servers
for agent chats.

## Let your coding agent build it

Paste this prompt into Claude Code, Codex, or another agent and say what the extension should do:

```text
Read https://edit.creso.dev/extension-skill.md and build a CresoEdit extension that …
```

The skill tells the agent how to pick the right kind of extension, write it, test it, and package it.

## A minimal extension

Add the crate with `cargo add creso-extension-api`, then write `src/main.rs`:

```rust,no_run
use creso_extension_api::extension::{self, Effect, Event};

fn main() -> std::io::Result<()> {
    extension::run(|event| match event {
        Event::Command { id, selection, .. } if id == "hello" => {
            let characters = selection.map_or(0, |selection| selection.text.chars().count());
            Effect::Message {
                text: format!("Hello! You selected {characters} characters."),
            }
        }
        _ => Effect::Error {
            message: "Unknown command".into(),
        },
    })
}
```

```toml
# extension.toml
id = "your-name.hello"
name = "Hello"
description = "Says hello and counts the selected characters."
version = "0.1.0"
api_version = 1
kind = "extension"
platform = "linux-x86_64"
dev_binary = "target/debug/creso-hello"

[[commands]]
id = "hello"
label = "Say Hello"
access = "read-selection"
```

A git dependency on a CresoEdit release tag (`{ git = "https://github.com/cresohq/cresoedit",
tag = "vX.Y.Z" }`) works as well and gives the SDK of that app release.

Build it with `cargo build`, then choose the folder in CresoEdit with **Settings → Extensions →
⋯ → Load Extension Folder…** and run **Say Hello** from the command palette.

The [template](https://github.com/cresohq/cresoedit/tree/main/crates/creso-extension-api/template)
is the same extension as a complete repository, with a GitHub Actions workflow that builds and
releases packages for every platform. The
[developer guide](https://edit.creso.dev/docs/rust-extensions/) covers the
manifest, every capability, packaging, and publishing. The `examples/` folder of this crate has a
complete extension for each kind of contribution.

## Optional features

- `files`: saves the user's files the way CresoEdit does, crash-safe and with their permissions,
  links and attributes kept.
- `testing`: starts your program in a test and talks to it like CresoEdit, including unsaved edits
  that come back after a crash. For `[dev-dependencies]`.

## Versions

The crate version follows [semver](https://semver.org) for the Rust API of this crate. It is
independent of the CresoEdit version.

The messages between CresoEdit and an extension have their own protocol versions, one constant per
protocol:

| Protocol | Constant | Version |
| --- | --- | --- |
| Commands and document sidebars | `extension::VERSION` | 1 |
| Sessions (views, editors, language tools) | `session::VERSION` | 1 |
| One-shot sidebar requests | `protocol::VERSION` | 1 |

The two kinds of version answer different questions. A protocol version says which extensions a
CresoEdit can run: new optional fields and new capabilities keep it, and a breaking protocol
change raises it by one. CresoEdit keeps running extensions built for the version before
(`VERSION - 1`, the N-1 rule), so an extension keeps working for at least one more breaking
change after it was built. The crate version says whether your code still compiles after
`cargo update`: a raised protocol version is always a new major release. The public structs and
enums are `#[non_exhaustive]`: build structs with `new` and the `with_…` methods, take them apart
with `..`, and give every `match` on an SDK enum a `_` arm. A new field of a non-exhaustive struct
or a new variant of a non-exhaustive enum then comes in a minor release. Only changes to the fixed
parts need a major release: the fields of variants your extension builds (new data arrives as a
new variant or a struct field instead), the few small value types kept exhaustive
(`editors::Cell`, `PageSize`, `CanvasPoint`, `Region`, `session::Handle`, `dialog::DialogError`,
`language::Severity`, `decorations::HintSide`), and removed or renamed items. Variants CresoEdit
sends (events, editor input) are non-exhaustive and may gain fields in a minor release: match them
with `..`. Fixes come in a patch release.

## Supported Rust version

Rust 1.100.1 or newer (`rust-version` in `Cargo.toml`).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT),
at your option. CresoEdit itself is licensed under the GPL-3.0-or-later; this crate, its examples,
and the extension template are not, so your extension can use any license.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
this crate by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without
any additional terms or conditions.
