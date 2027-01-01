# Build a Rust extension

A native extension is a ZIP containing `extension.toml` and an executable named `plugin`. One package can expose commands, clickable status buttons and a searchable sidebar of virtual text documents. You can change their behavior by replacing the ZIP, keeping the same editor build.

**Trust only software you would run yourself.** CresoEdit runs native extensions as your OS user. Selection permissions control what the editor sends and accepts over the protocol. A native executable can independently access files and the network. The separate [WebAssembly command API](extension-catalog.md) remains available for sandboxed commands.

**With a coding agent:** paste this prompt and say what the extension should do. The [skill](../skills/cresoedit-extension/SKILL.md) tells the agent how to pick the right kind of extension, build it, and test it.

```text
Read https://edit.creso.dev/extension-skill.md and build a CresoEdit extension that …
```

## Which SDK version

<!-- sdk-dependency:start -->
The SDK is the [`creso-extension-api`](https://crates.io/crates/creso-extension-api) crate on crates.io, with its API on [docs.rs](https://docs.rs/creso-extension-api). Add it with `cargo add creso-extension-api`, or as the template does: `creso-extension-api = "1.0.0"`. You need no checkout of the app. The SDK has its own version, independent of the app; [Compatibility](#compatibility) says how it relates to the protocol versions. Features marked **After v5.2.0** are documented here but are in no SDK version on crates.io yet: to use one, depend on a commit of `main` with `creso-extension-api = { git = "https://github.com/cresohq/cresoedit", rev = "<sha>" }`, and move back to a crates.io version once one contains it. Git dependencies on a CresoEdit release tag keep working.

The packager (`package-addon.py`) comes from a CresoEdit release tag. Take it from the release that published your SDK version or a newer one:

| SDK version | CresoEdit release |
| --- | --- |
| 1.0.0 | v4.0.0 |
| 1.1.0 | v4.5.0 |
| 1.2.0 | v5.0.0 |
| 1.2.1 | v5.1.0 |
| 1.2.2 | v5.2.0 |
<!-- sdk-dependency:end -->

The SDK (the `creso-extension-api` crate), its examples and the [template](../crates/creso-extension-api/template) are licensed under `MIT OR Apache-2.0`, unlike CresoEdit itself (GPL-3.0-or-later), so your extension can use any license. The crate [README](../crates/creso-extension-api/README.md) has a minimal extension and the supported Rust version.

## Build your first extension

The [template](../crates/creso-extension-api/template) is a complete extension in its own repository layout: a Cargo project, `extension.toml`, a README, and a GitHub Actions workflow that builds `macos-aarch64`, `linux-x86_64`, `linux-aarch64`, and `windows-x86_64` packages and attaches them to a release.

1. Copy `crates/creso-extension-api/template` into a new repository (or download it from GitHub; no checkout of the app is needed). Change `id` in `extension.toml` to `your-name.something`, and the names in both files.
2. Run `cargo build`.
3. Open **Settings → Extensions → ⋯ → Load Extension Folder…** and choose the folder. CresoEdit reads `extension.toml` and runs the executable that `dev_binary` names (the `cargo build` output, relative to the folder) in place. The extension is listed as **Development**. CresoEdit remembers the folder across restarts until you choose **Remove** in its details, which keeps the files.
4. After each `cargo build` or manifest change, click **Reload**. It reads the manifest again and restarts the extension's processes when the manifest or the executable changed. A development folder always runs on your machine, whatever `platform` says, so the value there does not matter while you only load a folder; `package-addon.py` replaces it with the build machine's platform when you package. A development folder only loads `kind = "extension"`.
5. **Show Log** in the details of the extension opens what the extension wrote to stderr (the last 500 lines) and its last 100 errors, crashes, and timeouts, with time stamps. The log is kept in memory for extensions that ran since CresoEdit started and never leaves your machine.

A mistake in `extension.toml` names the field and the reason, on load and in the Extensions list, for example `` Invalid add-on: commands[2].keybinding: unknown key `cmdd` ``. Indices count `[[commands]]` entries from 0.

To publish, set `version`, commit, and push the matching tag (`git tag v0.1.0 && git push origin v0.1.0`). The workflow attaches `<id>-<version>-<platform>.zip` for each platform to the release. Others install it with **Settings → Extensions → ⋯ → Install from URL…** and one of these links:

- the release page, `https://github.com/<owner>/<repo>/releases/tag/<tag>`, or the repository or `…/releases/latest` for the latest release: CresoEdit picks the ZIP whose name ends in `-<os>-<arch>.zip` for their machine
- one asset, `https://github.com/<owner>/<repo>/releases/download/<tag>/<file>.zip`

CresoEdit downloads the package, shows its name, version, and repository in the same trust dialog as **Install Trusted Native ZIP…**, and installs it only when the user agrees. In the details of the extension, **Check for Updates** on that extension looks at the latest release of the same repository. Tags such as `v1.2.0` let CresoEdit skip the download when nothing is newer.

## Publish your extension

To list your extension in CresoEdit's online catalog, open a pull request on
[cresoedit-addons](https://github.com/cresohq/cresoedit-addons) that adds
`submissions/<id>.toml`. It points to one commit of your public GitHub repository; you need no
signing key and publish no packages yourself.

```toml
id = "your-name.hello"                                # the id in extension.toml
repository = "https://github.com/your-name/creso-hello"
commit = "0123456789abcdef0123456789abcdef01234567"   # full SHA on the default branch
path = "."                                            # folder with extension.toml and Cargo.toml
license = "MIT"                                       # SPDX expression
license_file = "LICENSE"                              # optional
author = "Your Name"                                  # shown in the Extensions list
contact = "@your-name"                                # for the review
```

1. The extension builds like the [template](../crates/creso-extension-api/template): a native
   Rust extension (`kind = "extension"`) with a committed `Cargo.lock`, one executable, and a
   license file in the package folder or the repository root.
2. **Check Submission** runs on the pull request with a read-only token and no secrets. It checks
   that the pull request changes only that file and that the commit is on the default branch of
   `repository` (GitHub also serves commits of forks under the original name), parses
   `extension.toml`, checks that the ID matches the file name, is not reserved (`creso.*`), and is
   not taken by another repository, that `version` is higher than the published one, and that the
   license file exists. It then builds the commit on `macos-aarch64`, `linux-x86_64`,
   `linux-aarch64`, and `windows-x86_64`. Windows is optional: when only that build fails, the
   extension is published without a Windows package. The result is posted on the pull request.
3. The maintainer reviews the code at that commit. Every submission and every update is reviewed;
   nothing is published before the merge.
4. After the merge, the release workflow builds the same commit for all platforms in jobs
   without access to the signing key, checks that each package carries the reviewed
   `extension.toml`, and a separate job signs them into the catalog. Your license file is published
   next to the packages.

CresoEdit lists the extension as **Community**, with your `author` name and a **Source** link to
the repository at that commit. To update, raise `version`, push, and open a pull request that
changes `commit`. An ID stays with the repository it was first published from; if your project
moves, ask the maintainer, who can publish from the new repository once with the
`allow_source_change` override. The full format is in
[`submissions/README.md`](download-repo/submissions/README.md).

## Try Text Tools

Run these commands from the CresoEdit repository on the platform you want to use.

```sh
cargo build --locked -p creso-extension-api --example text_tools
cargo test --locked -p creso-extension-api --example text_tools
python3 scripts/package-addon.py \
  crates/creso-extension-api/examples/text_tools/extension.toml \
  target/addons --native target/debug/examples/text_tools
```

Open **Settings → Extensions → ⋯ → Install Trusted Native ZIP…** and choose the generated ZIP. The editor displays its name and commands without running the executable.

1. Select the three words `Hello Rust world` in a text editor. Click **Count words** in the status bar. The button changes to **3 words**.
2. Open Quick Open and type `>Text Tools`. Run **Uppercase Selection**. Undo restores the original text. **Sort Lines** works on the whole document, or on the lines you selected.
3. Open **Text Tools** in the sidebar. Search for `guide` and open **Text Tools Guide**. The example returns a bundled Markdown page and rejects saves with an explanation.
4. Turn the package off under **Settings → Extensions**. Its commands, button and sidebar entry disappear. Turn it on again to restore them.

See the [manifest](../crates/creso-extension-api/examples/text_tools/extension.toml) and the [whole implementation](../crates/creso-extension-api/examples/text_tools/main.rs).

## Build in a separate repository

The [template](#build-your-first-extension) is the easiest start. To begin from an empty project instead, run `cargo new my-extension` outside the editor workspace and put this entry under `[dependencies]` in its `Cargo.toml`. It is the same entry the template uses, so you need no checkout of the app. The SDK depends on Serde and serde_json. It has no GUI dependency. Its optional features `files` ([saving files](#saving-files)) and `testing` ([testing your extension](#testing-your-extension)) add a few small crates.

```toml
creso-extension-api = "1.0.0"
```

Create `extension.toml` next to `Cargo.toml`.

```toml
id = "your-name.reverse"
name = "Reverse"
description = "Reverse the order of the selected lines."
kind = "extension"
version = "1.0.0"
api_version = 1
platform = "linux-x86_64"   # only a placeholder: the packager sets it, and a loaded folder ignores it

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
        Event::Command { id, selection: Some(input), .. } if id == "reverse-lines" => {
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

Build and package it from the new project directory. The packager is one Python 3.11 script that needs no other file of the app: download it from the release named in [Which SDK version](#which-sdk-version). It fills in the build machine's OS and CPU as `platform`. Build separately on each target platform, or let the template's release workflow do it. Keep both the executable and ZIP within 32 MiB.

```sh
cargo build --release
curl -fsSLO https://raw.githubusercontent.com/cresohq/cresoedit/v5.2.0/scripts/package-addon.py
python3 package-addon.py extension.toml packages --native target/release/my-extension
```

Use a publisher-qualified package ID and short local command IDs. Each segment uses lowercase ASCII letters, digits or hyphens. To try an update, change the Rust handler, increase the package version and install the new ZIP.

## Protocol v1

The host reads the manifest during discovery and extracts the executable on first use. How commands, dialog answers and sidebar documents reach the executable depends on the package:

- **A package without views, editors, language tools and execution targets** starts for every event. A user action starts a process on a background executor with a cleared environment. It receives one versioned JSON envelope on stdin, replies on stdout and exits. `extension::run` handles this exchange. Each command has a 10-second timeout, each document action (list, open, save) 25 seconds. Encoded requests and responses are limited to 16 MiB each. No process state carries over between requests, so store durable state explicitly.
- **Any other package** has one running [session](#session-protocol-v1-foundation) per window, and its events arrive there. See [commands in a session](#commands-in-a-session).

Keep logs off stdout.

### Commands and status buttons

Declare up to 32 unique `[[commands]]`. Choose access per command. Leave the top-level `editor_access` unset. An event arrives as `Event::Command { id, selection, document, target, item, file, project }`.

| Command field | Data sent | Allowed result |
|---|---|---|
| Omit `access` or use `"none"` | Local command ID | No change, message or error |
| `access = "read-selection"` | ID, language key and selection | Same as above |
| `access = "edit-selection"` | ID, language key and selection | Also replace the captured selection |
| `access = "read-document"` | ID and the whole focused document as `document: Some(Document { path, language, text, selection })`, with unsaved changes | Same as `"none"` |
| `access = "edit-document"` | Same as `"read-document"` | Also edit that document or replace the selection |
| Add `status_label = "Count words"` to any command | Same as invoking that command from Quick Open | Also change its own button label |

A selection can contain up to 32 KiB of UTF-8. An empty selection represents the insertion point. Replacements can contain up to 256 KiB. The host checks the original editor and document revision before applying one undoable edit. It discards command results after a package reload. A package without a session handles one command at a time per window; with a session, different commands can run at the same time, but each only once. Messages and errors are limited to 4096 bytes.

**Whole documents.** `Document::text` holds up to 2 MiB; on a larger file the host does not run the command and says so. `Document::selection` is the selected byte range (empty at the cursor), and `selected()` and `line()` return the text at it. Answer with `Effect::EditDocument { edits, selection }`: up to 10,000 replacements in increasing order without overlap, each a UTF-8 byte range of the text you received, with at most 4 MiB of new text. For a package with a session the whole answer is one session message of at most 4 MiB, and JSON writes line breaks and quotes as two bytes, so send only the parts that change instead of the whole text of a large file. The host applies them as one undo step, only while the document is unchanged, and then selects `selection` in the new text if you set it.

**Opening files.** Every command can answer with `Effect::OpenFile { path, line, column }`. The path is relative to the project folder or absolute, and must stay inside the project. `line` and `column` count from 1 and are optional.

**Large clipboard replies.** Since API 1, Copy and Cut include an optional `clipboard_path`. If the JSON reply would exceed 2 MiB (`session::MAX_REPLY`), write the selected text as UTF-8 to that file (up to `MAX_CLIPBOARD`, 8 MiB) and omit `Effect.clipboard`. The host reads nonempty text and deletes the file after the request. Older hosts support inline replies only.

The host shows a command in Quick Open, menus and tooltips as `<extension name>: <label>`. A command `label = "SQLite: Show"` of the extension "SQLite Browser" appears as "SQLite Browser: SQLite: Show", so leave the extension name out of your labels. Status buttons use `status_label` as written.

The initial button label comes from the manifest. `Effect::Status` updates it until the inventory reloads. Labels must be nonempty single lines of at most 48 UTF-8 bytes. The host draws the button. Typing, scrolling and rendering never invoke the extension.

#### Commands in a session

A package with views, editors, language tools or execution targets handles its commands in the same process that serves those parts, so a command sees their state and can change it. Serve the capability `extension.event` and implement `Service::event`. A session that does not negotiate it gets its commands in a process of their own, like a package without a session:

```rust
impl Service for MyService {
    fn event(&mut self, context: &mut Context<'_>, event: Event) -> Reply {
        match event {
            Event::Command { id, .. } if id == "refresh" => {
                self.reload();
                Effect::Message { text: "Reloaded".into() }.into()
            }
            _ => Effect::None.into(),
        }
    }
    // `call` answers the views, editors and language tools.
}

fn main() -> std::io::Result<()> {
    session::serve(&[ui::CAPABILITY, EVENT_CAPABILITY], MyService::default())
}
```

The effects are the same as for other commands. A command starts the session if it does not run yet, and the session then stays for 10 minutes after the last command, so the next one finds the state again, also when the user installs or updates other extensions meanwhile. An event may take 60 seconds; report [progress](#session-protocol-v1-foundation) for anything slow and let the user cancel it. If the process crashed, running a command starts it again. `Context::settings()` holds the values of `[[settings]]`.

### Menus, conditions and shortcuts

A command can also appear in context menus, only where it applies, and have a default shortcut:

```toml
[[commands]]
id = "outline"
label = "Show Outline"
menus = ["explorer", "tab", "editor"]
when = ["file", "extension:md"]
keybinding = "cmd-shift-m"
```

| Field | Meaning |
|---|---|
| `menus` | Context menus that list the command: `explorer` (an Explorer item), `tab` (a file tab), `editor` (the text editor) |
| `when` | Up to 8 conditions that must all hold. The command palette and the menus hide the command otherwise |
| `when_any` | Up to 8 conditions of which at least one must hold, checked next to `when`. One entry per file type covers `extension:sqlite`, `extension:db` and so on |
| `palette` | `palette = false` keeps the command out of the command palette, so it shows only in its `menus` (needs `menus`). Shortcuts and status buttons still work, but a command needs `menus` to be hidden. Default `true` |
| `project` | `project = true` adds the folder of the open project to `Event::Command` as `project: Some(path)`. `None` without an open project. Default `false`. |
| `focused_file` | `focused_file = true` adds the focused file to `Event::Command` as `file: Some(FocusedFile { path, language })`. Without it `file` is `None`. Default `false` |
| `keybinding` | Default shortcut: one or two keystrokes such as `cmd-shift-m` or `cmd-k m`, with `cmd`, `ctrl`, `alt` and `shift`. `cmd` is the main modifier, so it is Ctrl on Linux. The first keystroke needs `cmd`, `ctrl` or `alt` unless it is an F key |

Commands accept the [view conditions](#views) plus `folder` and `selection`. In the Explorer and tab menus, `file`, `folder`, `extension:` and `language:` test the clicked item. Everywhere else they test the focused file.

| `when` entry | Holds when |
|---|---|
| `folder` | The menu belongs to a folder in the Explorer |
| `selection` | The editor has a non-empty selection |

A command chosen from the Explorer or a tab receives the item in `Event::Command { target: Some(Target { path, is_folder }), .. }`. From the palette, the status bar, the editor menu or a shortcut, `target` is `None`. Selection access works as above in every case. In SSH projects the path is an `ssh://host/path` URL. A command with `focused_file = true` also receives `file`, the file that has focus in the window (`None` when no file editor is focused), from every entry point including the Explorer and tab menus, where `target` names the clicked item. Match `Event::Command` with `..`, so that new fields don't break your build.

Shortcuts are listed under the extension's name in **Settings → Keybindings**, where users can change or remove them. An extension shortcut never takes a key from a built-in shortcut, a user's shortcut, or an earlier extension. Such a key is skipped, and the settings list the conflict. When a shortcut's conditions don't hold, CresoEdit shows a message instead of running the command. Disabling or removing the extension removes its menu entries and shortcuts in every window.

### Dialogs

A command can ask the user something instead of answering right away. Return `Effect::Dialog` with one of the [dialog types](../crates/creso-extension-api/src/dialog.rs):

| Dialog | Looks like | Answer |
|---|---|---|
| `Dialog::Pick` | A Quick Open list with a filter, up to 1000 items with an optional detail line. Set `multiple = true` to let the user check several (Tab or a click) | `Response::Picked { ids }` |
| `Dialog::Input` | A form with up to 8 fields: `text`, `multiline`, `number` (optional `min` and `max`), `checkbox` and `choice` (up to 100 options), each with an optional default and error message | `Response::Submitted { values }` by field id |
| `Dialog::Notification` | Info, warning or error text of up to 4096 bytes. Without buttons it appears in the status bar and needs no answer; with up to 3 buttons it is a corner toast | `Response::Button { id }` |

Every answer can also be `Response::Cancelled` (Escape, a click outside, × on a toast, or a newer dialog of the same extension). The answer arrives as `Event::Answer { command, answer, .. }`, where `answer.token` is the token the dialog carried. A package without a session is started again for it, so put the state you need into the token: no process state carries over. The answer may return everything the command itself may return, including the next dialog. A command with `access` also receives `selection` or `document` as they are at the time of the answer, so a dialog can ask how to change the text and the answer changes it. Both are absent when no editor is focused any more or there is too much text; the answer itself always arrives. To show field errors, return the same form with `error` set on the wrong fields; the host already checks numbers and required choices before it sends the form.

```rust
Event::Command { id, .. } if id == "greet" => Effect::Dialog {
    dialog: Dialog::Pick(Pick::new(
        "pick",
        "Choose a greeting",
        vec![PickItem::new("hello", "Hello")],
    )),
},
Event::Answer { answer, .. } => match answer.response {
    Response::Picked { ids } => Effect::Message { text: format!("Picked {ids:?}") },
    _ => Effect::None,
},
```

A window shows one dialog at a time. A newer dialog of the same extension replaces the open one, and the open one is answered as cancelled. While another extension's dialog or an editor dialog such as Settings is open, a new dialog is answered as cancelled right away and the status bar says so. Text Tools' **Greet Someone…** command walks through a list, a form with an error and a toast with a button in [`greeting.rs`](../crates/creso-extension-api/examples/text_tools/greeting.rs). Match `Event` with a `_` arm, so new events do not break your build.

### Virtual documents

Set `document_search = "Search notes…"` above the first command in the manifest to enable a document sidebar. A sidebar-only package can omit commands. Handle `Event::Documents` with the [document protocol types](../crates/creso-extension-api/src/protocol.rs).

| Request | Expected result inside `Effect::Documents` |
|---|---|
| `Action::List` | `Response::List` with at most 256 items per page, unique stable IDs, folder or document kinds and `has_more`. Page numbering starts at 1. |
| `Action::Open` | `Response::Document` with a title, language extension such as `md`, text and an opaque revision. |
| `Action::Save` | Check the revision, persist the text, then return `Response::Saved` with the new revision. Return `Effect::Error` on a conflict. |

IDs, item labels, titles, language keys and revisions must be nonempty single lines of at most 1024 UTF-8 bytes.

Set `document_management = true` only if you handle all four additional actions introduced in SDK 1.2. The sidebar calls folders notebooks and documents notes. Keep IDs stable across renames and moves. Reject stale entries and return `Response::Error` on failure.

| Request | Expected result inside `Effect::Documents` |
|---|---|
| `Action::Create` | Create the requested kind with the given title under `parent` (only folders at the root). Return `Response::Created` with the new item. The host opens new documents by ID. |
| `Action::Rename` | Change just the listed item's title and return `Response::Changed`. |
| `Action::Move` | Move the listed document to the folder identified by `parent` and return `Response::Changed`. |
| `Action::Trash` | After the host asks for confirmation, move the document or empty folder to recoverable trash and return `Response::Changed`. Refuse nonempty folders and permanent deletion. |

Set `document_icon = "notebook"` to replace the default puzzle icon of the sidebar.

A sidebar that needs a token or password sets `credential_help = "Where to find the token…"` (one line, at most 512 bytes). CresoEdit then shows a field for it in the sidebar, checks it with an `Action::List` request, stores it in its configuration folder, and passes it as `secret` with every `Event::Documents`. Answer `Response::Error { needs_credentials: true, .. }` to ask the user for it again. Commands, views and editors never receive it, and packages without `credential_help` receive no credentials. The [Joplin extension](https://github.com/cresohq/cresoedit-extensions/blob/main/extensions/joplin/src/main.rs) is a complete example.

## Session protocol v1 (foundation)

Some interfaces need one process that answers many requests: [views](#views), [custom editors](#custom-editors), [language tools](#language-tools) and [execution targets](#execution-targets).

**One process per window.** Views, editors, language tools and commands of a package share one session per window, so they share the state of your `Service` (up to v3.8.0 every kind had a process of its own, with a purpose such as `views`). The first part that is used starts the process, and it ends when the last one lets go: no visible view, no open tab or file, and no command in the last 10 minutes. Its purpose is `extension`. The capabilities in the handshake tell which parts the host and your package support; pass all of yours to `session::serve`. Only an execution target runs in a separate process per chat. Reloading or updating other extensions leaves the session alone.

Messages are JSON lines of at most 4 MiB on stdin and stdout, defined in [`session.rs`](../crates/creso-extension-api/src/session.rs).

1. **Handshake.** The host sends `hello` with the protocol version, a purpose and the capabilities it wants. The process answers `ready` with the same version and the subset it supports. A version the host does not support, an unrequested capability or a missing required one stops the process before any request.
2. **Requests.** Each request has a unique id, a method, a deadline in milliseconds and optionally an opaque resource handle and revision. Every request gets exactly one `result`, `error` or `cancelled` answer. The SDK runs requests in order. Long work should check `Context::is_cancelled`, or [answer later](#answering-later-and-reporting-on-your-own).
3. **Cancellation and deadlines.** When the deadline passes or the owner stops waiting, the host sends `cancel` and ignores a late answer.
4. **Handles.** The host issues handles for its resources and sends `release` when it drops one. Handles reveal nothing about the resource.
5. **Limits.** The host bounds the requests waiting for an answer and the messages waiting to be written. Cancelled requests count against the limit until the process answers them. If the process stops reading, new requests fail with a busy error instead of blocking the editor.
6. **Rate and size limits**. One extension cannot flood the editor. Every limit is a fixed counter per message; nothing runs while the extension is quiet. A short burst above a rate is dropped and the extension keeps running; each kind is written to **Show Log** at most once per minute with the number of dropped messages. A flood that lasts 10 seconds, a reply above the protocol maximum or a full outgoing queue stops the session like a crash: the process and its helpers end, tabs show the stopped notice with the reason, unsaved edits stay recoverable as after any process loss, and nothing restarts it. First-party extensions stay far below these limits.

    | Limit | Soft (dropped) | Hard (session stops) |
    | --- | --- | --- |
    | Refresh requests (`Notifier::refresh`), all views together; each view also renders at most every 500 ms | more than 20 per second | above 20 per second for 10 seconds |
    | Dialogs and progress updates, together | more than 50 per second | above 50 per second for 10 seconds |
    | Notifications such as `Notifier::publish`, all together | more than 100 per second, or above 2 MiB each | above 100 per second for 10 seconds |
    | Reply (`result`) size | above 2 MiB (4 MiB for `extension.event`): the request fails with an error | above 4 MiB (the line limit) |
    | Messages waiting to be written to the process | – | more than 128 (the process stopped reading) |

7. **Dialogs and progress.** At any time the process can send `dialog` with the same [dialog types](#dialogs) as commands. The host sends the answer back as `answer`, not as a request; a custom editor's dialog that names a document `handle` is answered as [input on that document](#dialogs-for-a-document). `Context::show` sends a dialog during a request and `Notifier::show` from another thread. During a request, `Context::progress(title, percent, cancellable)` shows the title (up to 128 bytes) and an optional percentage in the status bar, at most 10 updates per second; the SDK and the host drop faster ones. A cancellable item has a × that sends `cancel` for that request. The item disappears when the request is answered, fails or the session stops, and dialogs of a stopped session close without an answer.
8. **End.** `shutdown` asks the process to exit. The host kills it after a short grace period and reaps it. After a crash, a protocol violation or an incompatible handshake, all waiting requests fail. The session stays stopped until the extension is disabled and enabled again or updated. The host never restarts it automatically and never repeats a request.

[Word Session](../crates/creso-extension-api/examples/word_session/main.rs) is a complete example that keeps text per handle. Run its tests with `cargo test --locked -p creso-extension-api --example word_session`.

### Answering later and reporting on your own

`Service::call` and `Service::event` run one after another. Work that waits for something else, such as a language server or the network, would hold up every request behind it. Take a `Responder` instead, hand it to another thread and return `Reply::Deferred`:

```rust
fn call(&mut self, context: &mut Context<'_>, request: Incoming) -> Reply {
    let Some(responder) = context.defer() else {
        return Reply::Cancelled;
    };
    std::thread::spawn(move || {
        let found = search(&request, || responder.is_cancelled());
        responder.reply(Reply::encode(&found));
    });
    Reply::Deferred
}
```

The session goes on with the next request meanwhile, and answers may arrive in any order. `Responder::is_cancelled` turns true when the user no longer waits, `Responder::progress` shows progress like `Context::progress`, and dropping a responder answers with an error.

The `Notifier` passed to `Service::start` sends messages from any thread without a request: `refresh` asks for a render of a view, `show` shows a dialog, and `publish` sends [problems of a file](#language-tools). `Notifier::supports` tells whether the host negotiated a capability, for example `language.publish`; without it, `publish` does nothing and returns `false`.

## Views

A package can add live status bar items, sidebar trees and [sidebar panels](#panels). CresoEdit draws them from data the package returns, and the package never draws anything itself. Try [Project Statistics](../crates/creso-extension-api/examples/project_stats/main.rs), with its [manifest](../crates/creso-extension-api/examples/project_stats/extension.toml):

```sh
cargo build --locked -p creso-extension-api --example project_stats
python3 scripts/package-addon.py \
  crates/creso-extension-api/examples/project_stats/extension.toml \
  target/addons --native target/debug/examples/project_stats
```

Install the ZIP and open a project. The status bar shows the number of files. The puzzle button in the sidebar opens a tree of file types. Save a file and both update. In an SSH project the extension cannot read remote files, so it lists the files you saved there.

Declare up to 8 `[[views]]` and the events they receive:

```toml
events = ["project", "saved"]

[[views]]
id = "count"
kind = "status"          # or "tree" or "panel" for a sidebar panel
title = "Files"          # status bar menu entry, and the panel heading
when = ["project", "!remote"]
```

| `when` entry | Holds when |
|---|---|
| `project` | A project is open |
| `local` / `remote` | A local or SSH project is open |
| `file` | A file editor has focus |
| `language:<key>` | The focused file has that language, for example `language:rust` |
| `extension:<ext>` | The focused file's name ends in `.<ext>` (any case), for example `extension:md` |

Prefix an entry with `!` to negate it. All entries must hold. A status view is visible while its conditions hold. A tree or panel view is visible while its sidebar panel is open.

**Lifecycle.** Installing a package starts nothing. When the first view becomes visible, CresoEdit starts the package's [session](#session-protocol-v1-foundation), or joins the running one, and uses the capability `ui.views`. When the last view is hidden, it lets go of the session. Serve it with `session::serve(&[ui::CAPABILITY], service)` and the [view types](../crates/creso-extension-api/src/ui.rs):

| Request | Parameters | Answer |
|---|---|---|
| `ui.events` | `EventBatch`: visibility changes and subscribed events | anything |
| `ui.render` | `RenderParams { view }` | `ViewModel::Status`, `Hidden`, `Tree` or `Panel`, matching the view's kind |
| `ui.activate` | `ActivateParams { view, item }` after a click on a status item or tree leaf | `Activation` with an optional message, `refresh` and an `open_url` [action](#panels) |

Every status item that applies in the open project is listed in the status bar's context menu. Unticking it hides the item for that project only. A hidden item counts as invisible, so it costs the package nothing. [GitHub Stars](https://github.com/cresohq/cresoedit-extensions/blob/main/extensions/github-stars/src/main.rs) is a complete status item that refreshes itself on a timer and opens a web page when clicked.

A session first receives `Visibility` for each visible view, plus the current `Project` and `ActiveFile` if subscribed. After that, only changes are sent. Several changes are combined into one batch, and only the newest project and active file are kept. After each batch, CresoEdit renders every visible view again. A package can also request a render at any time with the `Notifier` passed to `Service::start`. CresoEdit renders only visible views, at most every 500 ms per view. Status labels are limited to 48 bytes, tree texts to 256 bytes, and trees to 2000 items and 8 levels.

### Panels

A view with `kind = "panel"` fills the sidebar with a header, a searchable list, a detail section and a form. The package sends a bounded data model; CresoEdit draws it, handles focus, theme and keyboard, and sends back what the user does. There is no bottom dock: the sidebar covers lists, details and forms, and the panel shares its button column with trees. Try [Data Browser](../crates/creso-extension-api/examples/data_browser/main.rs), with its [manifest](../crates/creso-extension-api/examples/data_browser/extension.toml): a panel of a million synthetic records and a second one with a task form.

```sh
cargo build --locked -p creso-extension-api --example data_browser
python3 scripts/package-addon.py \
  crates/creso-extension-api/examples/data_browser/extension.toml \
  target/addons --native target/debug/examples/data_browser
```

A panel is visible only while the user has it open. A hidden panel receives no requests. The panel is its own view in the window: it redraws only when its own model or rows change.

| Request | Parameters | Answer |
|---|---|---|
| `ui.render` | `RenderParams { view }` | `ViewModel::Panel(PanelModel)`: everything except the rows |
| `ui.panel-rows` | `RowsParams { view, offset, limit, query }` | `Rows { rows, total }` |
| `ui.panel-event` | `EventParams { view, event }` | `Activation` with an optional message and `refresh` |

The [panel types](../crates/creso-extension-api/src/ui/panel.rs) describe:

- **Header:** up to 8 `actions` (`id`, `label`, optional `icon`). A press sends `PanelEvent::Action`. The icon comes from a fixed set (`Icon`).
- **List:** `total` rows, and a `search` placeholder to make it searchable. CresoEdit asks for the visible rows in pages of up to 100 (`limit`), keeps a few pages and drops the farthest. A row has an `id`, a `title`, an optional `subtitle` and `icon`, and a `tone` (`default`, `muted`, `info`, `success`, `warning`, `error`). With a search, `query` holds the text and `total` of the answer replaces the count. A click, or Enter after the arrow keys, sends `PanelEvent::Select { row }`. `selected` names the row to highlight.
- **Detail:** an optional section with a `title`, a `text` of up to 8 KiB (line breaks kept; `mono: true` shows it in a monospace font), up to 64 key-value rows and an optional `table` for results. A table has 1 to 16 `columns` (titles) and up to 100 `rows` of cell texts; a cell is a single line of up to 256 bytes, a row may have fewer cells than columns, and a wider table scrolls sideways. Anything above these limits is rejected as a protocol error.
- **Form:** an optional form with a `submit` label and the [dialog fields](#dialogs). Submitting checks the values like a dialog does, then sends `PanelEvent::Submit { values }`. The form keeps what the user typed until its `fields` change.

After an event, answer with `refresh: true` when the model or the rows changed. CresoEdit then renders the panel again and fetches the visible rows again; without it nothing is requested. A package can also ask for a render at any time with the `Notifier`. Limits: 1,000,000 rows, 8 actions, 64 detail rows, a table of 16 columns and 100 rows, 8 form fields, 100 rows per page and queries of 256 bytes. A model or page that breaks a limit is rejected as a protocol error.

**Host actions.** The answer to `ui.panel-event` can carry `action` next to `message` and `refresh`; CresoEdit does it after the answer. It is additive: answers without `action` work as before, and the session protocol stays at version 1.

| `action.type` | Fields | Effect |
|---|---|---|
| `open_file` | `path` | Opens the file in an editor tab. |
| `editor_input` | `path`, `input` | Runs `input` in the open [custom editor](#custom-editors) tab of the same extension that shows the file `path`, as if the user had pressed it. Only `Input::Command { id }` (a toolbar command) and `Input::Submit { id, text, backwards }` (a toolbar prompt) are accepted, with ids and texts of up to 1024 bytes. |
| `open_url` | `url` | Opens a web page in the user's browser. `url` is a complete `https://` address of up to 2048 bytes in printable ASCII; anything else is a protocol error. |

`path` is absolute or relative to the project folder, up to 1024 bytes, and must stay inside the project: paths with `..` and files outside the folder are refused with a message in the status bar, and nothing is opened. Without an open project nothing happens; a panel learns the folder from the `project` event. For `editor_input` CresoEdit looks for a tab of the extension that sent the answer with exactly that path: a tab of another extension is never touched, and without a matching, loaded tab the user only sees a short message. The answer to `ui.activate` (status items and trees) may only carry `open_url`; any other action there is a protocol error. The panel and the tab share your `Service`, but only the host changes what the tab shows, so use `editor_input` to drive it.

To use `open_url`, serve the capability `ui.open-url` (`ui::OPEN_URL_CAPABILITY`) next to `ui.views`, and send the action only when `Service::start` received it. CresoEdit 4.4.0 and older do not offer it and reject the answer, so show a message there instead.

[Data Browser](../crates/creso-extension-api/examples/data_browser/main.rs) shows `open_file` and `editor_input`: its **Query** panel runs a form query, shows the rows as a table with a monospace summary, opens `sample.browse` from a header button (`open_file`) and, after each query, switches that tab to the queried table (`editor_input`).

Keyboard: Tab and Shift-Tab move between the search field, the list and the form fields. ↑ and ↓ move through the list while the search field or the list has the focus, Enter picks the highlighted row, and Escape clears the search, then hands the focus back to the editor.

## Custom editors

A package can open files in its own editor tab. CresoEdit draws a grid of rows and columns from data the package returns, or [a canvas of tiles](#canvas-editors) the package draws. By default the package owns the file, edits and undo. A [text buffer editor](#text-buffer-editors) shares them with the text editor. Try [Env Editor](../crates/creso-extension-api/examples/env_editor/main.rs) with its [manifest](../crates/creso-extension-api/examples/env_editor/extension.toml).

```sh
cargo build --locked -p creso-extension-api --example env_editor
python3 scripts/package-addon.py \
  crates/creso-extension-api/examples/env_editor/extension.toml \
  target/addons --native target/debug/examples/env_editor
```

Install the ZIP and open a `.env` file. It shows as a Key / Value grid; type into a cell, add a variable, undo, and save. [Byte Editor](../crates/creso-extension-api/examples/byte_editor/main.rs) opens binary files of any size, has a Go to Offset prompt, and restores unsaved edits after a crash. The [Hex Editor](https://github.com/cresohq/cresoedit-extensions/blob/main/extensions/hex-editor/src/main.rs) is a larger example: it moves its own cursor and paints a selection that runs across rows.

Declare up to 16 `[[editors]]`:

```toml
[[editors]]
id = "env"
title = "Env Editor"     # shown in Open With
extensions = ["env"]     # file extensions without case; also matches the dotfile `.env`
binary = false           # also offer it for files that look binary
default = true           # open matching files here; false offers it only in Open With
```

Files with a matching extension open in the first default editor; files that look binary open in the first `binary` editor when no other tab type shows them. **Open With** in the Explorer and tab context menus lists every editor for the file and the text editor. Files on SSH hosts open as before.

**Lifecycle.** Installing a package starts nothing. The first open tab of the package starts its [session](#session-protocol-v1-foundation), or joins the running one, and uses the capability `ui.editors`; each tab gets its own handle. Serve it with `session::serve(&[editors::CAPABILITY], service)` and the [editor types](../crates/creso-extension-api/src/editors.rs):

| Request | Parameters | Answer |
|---|---|---|
| `editor.open` | `OpenParams { editor, path, recovery }` | `Layout`: rows, columns, row header, toolbar, status, cursor, flags |
| `editor.rows` | `RowsParams { start, count }` | `Rows`: at most `count` rows of styled cell texts |
| `editor.input` | `InputParams { input, selection, visible_rows }` | `Effect`: changed rows, new layout, selection, status, dirty, clipboard, message |
| `editor.save` | `SaveParams { path }`: the tab's path, or the new one for Save As | `Effect` |
| `editor.reload` | none; the file changed on disk and the tab has no edits | `Layout` |
| `editor.restore` | `RestoreParams { steps }` on a fresh handle, only for editors supporting recovery | `Layout` |
| `editor.tile` | `TileParams { page, scale, x, y, width, height, path }`, only for [canvas editors](#canvas-editors) | `Tile { format }` |

**Widths.** A column's `width`, its `gap` and the `Layout`'s `row_header_width` count characters of the editor font (a monospace font, so a width of 10 is as wide as ten characters). The header column adds one more character of space. A `row_header_width` of `0` hides the row header.

CresoEdit asks only for the rows on screen, in pages of 64, and caches up to 48 pages, so a document may have millions of rows. After an `Effect` with `changed`, it drops the cached rows that changed and asks again. Inputs are sent one at a time, in order, with the selection at that moment. Answer `editor.rows` with `Reply::encode(&rows)`: it writes the JSON straight from the typed rows instead of building a `serde_json::Value` first, which is several times faster for a page of thousands of styled cells.

**Input.** Without `own_navigation`, CresoEdit moves the cursor and selection itself (arrows, Page Up/Down, Home/End, Shift to select, clicks and drags) and sends `select` only when the layout sets `selection_events`. A mouse click arrives as `click` in every layout, not as `select`. With it, those keys go to the package, a drag arrives as `drag` with the cell under the pointer, select all as `select_all`, and `visible_rows` says how many rows a page holds. CresoEdit draws the cursor cell and a rectangular selection between `anchor` and `cursor`; a package with another kind of selection leaves `anchor` empty and paints its selection with cell styles. Typed text arrives as `text`, other keys as `key` with modifiers, toolbar buttons as `command`, and Copy, Cut, Paste, Undo and Redo as their own inputs. Every other shortcut, such as Save, stays with CresoEdit. `read_only` documents get no editing input.

**Prompts.** A toolbar button with a `prompt` opens a text field under the toolbar instead of sending `command`. Enter sends `submit` with the button's id, the text, and `backwards` when Shift was held; the field closes unless `keep_open` is set, and Escape closes it. The `prompt_message` of the answer shows next to the field (`No results`, `At 0x1F`). A prompt can claim the `find` or `go_to` shortcut (⌘F and ⌘G, Ctrl elsewhere) while the tab has focus; without one, those keys keep their usual meaning. The `edit` shortcut opens the selected cell with Enter, F2 or a double click. Typing starts a replacement. Set `CellText.edit_text` to prefill the field with a different value from the displayed `text`. For example, [Creso Tables](https://github.com/cresohq/cresoedit-extensions/blob/main/extensions/tables/src/workbook.rs) displays a cached result of `8` and edits `=A1*2`. Both values must be single lines of at most 1024 bytes. The deadline for `submit`, `command`, `answer`, `copy` and `cut` is one minute. Other inputs have ten seconds.

**Wide rows.** If the requested page would exceed the 2 MiB limit for a reply, return as many complete rows as fit, starting at the requested offset. The host asks for the remaining rows until the page is full or the extension returns an empty list.

**Saving.** CresoEdit tracks the dirty flag the package reports. By default the host checks the size and modification time before an in-place save. Set `own_save_conflicts` only if the package checks for external changes itself and protects unsaved edits on conflict. Every save names the path to write. After Save As the document belongs to the new path, also for reloads. Cell texts and labels are limited to 1024 bytes without line breaks, layouts to 256 columns and 32 tools, and answers to 512 rows.

### Recovering file edits

**Settings → Editor → Extension editors → Recover unsaved edits** (`extension_editor_recovery`, off by default) applies to newly opened file tabs. If the process stops, the tab offers **Restore edits** once a compatible package is enabled. The user starts recovery explicitly. Closing the tab or quitting CresoEdit drops its in-memory journal. Unconfirmed input, including a cell still being typed, is outside the journal. Text buffer editors already keep their edits and undo in CresoEdit.

1. When `OpenParams.recovery` is true, opt in by returning a stable `Layout.recovery_format` such as `grid.v1`. Omit it otherwise. Change the format name when replay semantics change. The same window, extension ID, editor ID and format must match to restore a tab.
2. With each successful edit, undo or redo, return `Effect.recovery` as `{"type":"record","context":...}`. The host keeps the original `InputParams` and your context, up to 8 KiB of JSON. Capture the state needed to interpret the input, such as the active sheet and filter or the byte offset and insert mode. Skip navigation and failed edits. The host reserves 16 KiB of the 4 MiB request for recovery framing on large inputs.
3. [Save atomically](#saving-files). The host retains the original file handle and records successful save boundaries for undo. A successful `editor.reload` starts a new journal. Return `{"type":"reset"}` when an input explicitly discards all edits and reloads the file.
4. On recovery, `editor.open` supplies the original file or a private temporary copy if it was replaced. Open it immediately and retain its contents or file descriptor. The host then sends ordered batches of up to 256 steps via `editor.restore`. Apply each `RestoreStep::Edit` in memory. Treat `Saved` as a history marker. If it contains a path, adopt that file for future conflict checks. **Never write files, change the clipboard or repeat external actions during restore.** Reject inconsistent edits. Return the resulting layout, including the same format, after each batch.

The host discards failed handles and retains the journal for a retry. If another program replaced or removed the saved version, use **Save As** to keep both versions. If the original bytes were rewritten in place, the host refuses to apply edits to different content. See the [Hex Editor](https://github.com/cresohq/cresoedit-extensions/blob/main/extensions/hex-editor/src/recovery.rs) and [Creso Tables](https://github.com/cresohq/cresoedit-extensions/blob/main/extensions/tables/src/workbook/recovery.rs) examples.

### Saving files

An editor that owns its file must not write into it directly: a crash or a full disk would leave half a file, and recovery needs the original bytes. The SDK has the save CresoEdit itself uses for text files. Turn on its `files` feature:

```toml
creso-extension-api = { version = "1.2.0", features = ["files"] }
```

[`files::atomic_write`](../crates/creso-extension-api/src/files.rs) writes a temporary file next to the target and swaps it in. The file keeps its permissions, owner, extended attributes and other hard links, and a symlink stays a link. A read-only or locked file is refused with a `SaveError` whose text you can return as the error of `editor.save`. `atomic_write_with` streams the content, `atomic_create_with` never replaces anything. `files::is_remote` recognizes paths on SSH hosts, which an extension cannot open. Env Editor saves this way.

Whether the file changed since you read it is yours to check first (see `Layout.own_save_conflicts`), or leave it to CresoEdit.

### Canvas editors

A canvas editor draws pictures instead of rows: images, diagrams, rendered previews. The package draws the visible part as tiles; CresoEdit scrolls, zooms (pinch, ⌘+ and ⌘−, ⌘0 for the starting view, or the zoom buttons in the tab's status line, including **Fit Width** and **Fit Page**) and composes the tiles. Try [PPM Viewer](../crates/creso-extension-api/examples/ppm_viewer/main.rs) with its [manifest](../crates/creso-extension-api/examples/ppm_viewer/extension.toml):

```sh
cargo build --locked -p creso-extension-api --example ppm_viewer
python3 scripts/package-addon.py \
  crates/creso-extension-api/examples/ppm_viewer/extension.toml \
  target/addons --native target/debug/examples/ppm_viewer
```

Install the ZIP and open a `.ppm` file. Drag to select a rectangle: CresoEdit draws it while the mouse moves and the status line shows its size. Copy puts `x y width height` on the clipboard and Escape clears it. Run its tests with `cargo test --locked -p creso-extension-api --example ppm_viewer`.

```toml
[[editors]]
id = "ppm"
title = "PPM Viewer"
extensions = ["ppm"]
surface = "canvas"       # default "grid"; a canvas cannot be a text buffer editor
```

1. **Size.** `editor.open` and `editor.reload` return a `Layout` with `canvas` and no columns: `{"width": 640, "height": 480}` for one page, or `{"pages": [{"width": 612, "height": 792}, …]}` for pages that CresoEdit stacks from top to bottom (up to 10 000 pages, sides up to 2^20 logical pixels). Toolbar, status, `dirty`, `read_only` and `recovery_format` work as for grids. A new `canvas` in an `Effect`'s layout changes the size; every tile is drawn again.
2. **Tiles.** `editor.tile` sends `TileParams { page, scale, x, y, width, height, path }`. `scale` is pixels per logical pixel (the zoom times the display's scale factor), and `x, y, width, height` are a rectangle in pixels of the page drawn at that scale, at most 1024 × 1024. Write exactly that rectangle to `path`, a file owned by CresoEdit, as a PNG or as raw RGBA (`width × height × 4` bytes, rows from the top, alpha not premultiplied), at most 4 MiB, and answer `Tile { format: "png" | "rgba" }`. CresoEdit deletes the file. A tile may take up to ten seconds; it runs beside input, not after it.
3. **Caching.** CresoEdit asks only for the tiles on screen and one screen ahead in the scroll direction, at most four at a time, and keeps up to 64 MiB of decoded tiles per tab (twice the tiles on screen on displays that need more), dropping the least recently shown first. Until a tile arrives, its page shows a placeholder; after a zoom, the tiles of the previous zoom are stretched until the new ones arrive. Answers for an older revision or zoom are dropped. A tile whose request failed is asked for again only after the next change or zoom. A tab that is not visible asks for nothing.
4. **Input.** A press, drag and release of the left button arrive as `pointer` with `action` (`down`, `drag`, `up`), `point` (`page`, `x`, `y` in logical pixels of the page; a drag stays on the page it started on, also outside it), `count` (2 for a double click) and modifiers. Every input also carries `view_page`, the page in the middle of the view, for example for page tools. Since API 1, set `canvas.view_events = true` when replacing overlays to receive `select` when that page changes. The host combines changes while busy. Reply with replacement overlays only, keeping `view_events` set while needed. Replacing overlays without the flag stops notifications. Older hosts ignore the flag. Drags waiting for the extension are combined, so only the newest point is sent. Arrow keys, Page Up/Down, Home and End (and ⌘↑/⌘↓) scroll the view in CresoEdit. Every other key, typed text, toolbar button, Copy, Cut, Paste, Undo, Redo and Select All goes to the package as for grids with `own_navigation`; `read_only` documents get no editing keys.
5. **Changes.** An `Effect` can set `canvas.redraw` to regions (`page`, `x`, `y`, `width`, `height` in logical pixels, at most 256) whose tiles CresoEdit asks for again, showing the old ones until the new ones arrive; `changed: "all"` redraws everything. `canvas.overlays` replaces the shapes CresoEdit draws above the tiles, up to 512: `rect` (a region with `filled`), `line` (`from` and `to` as `[x, y]`) and `label` (one line of up to 256 bytes at `x`, `y`), each with a theme `tone`; coordinates stay within ±4 194 304 logical pixels of the page's corner. Use overlays for selections and handles: they follow the pointer without drawing a tile. Opening and reloading start without overlays. `canvas.reveal` names one region to scroll into view (a search match, the top of a page): CresoEdit puts its top-left corner near the top-left of the view along each axis where it is not already entirely visible.
6. **Saving** goes through `editor.save` with the same conflict checks and [recovery](#recovering-file-edits) as grid editors; recorded inputs include `pointer`.

The [Image Editor](https://github.com/cresohq/cresoedit-extensions/blob/main/extensions/image-editor/src/main.rs) is a complete canvas editor: crop handles and the shape being drawn are overlays, a drawn shape redraws only its box, and Resize & Compress asks through a form.

#### Dialogs for a document

An editor can ask about one open document with `Context::show_for(handle, dialog)` instead of `Context::show`. The answer then arrives as `editor.input` with `{"type": "answer", "answer": …}` on that document, so the editor answers with an `Effect` that updates the tab, and a recorded answer is replayed like any other input. When the tab was closed meanwhile, the answer goes to `Service::answer` as usual.

### Text buffer editors

Use this mode for another view of a local text file. [CSV Table](../crates/creso-extension-api/examples/csv_table/main.rs) is a small complete example, and [Creso Tables](https://github.com/cresohq/cresoedit-extensions/blob/main/extensions/tables/src/main.rs) uses the mode for CSV and TSV. Add the following entry to a native extension manifest.

```toml
[[editors]]
id = "table"
title = "Table"
extensions = ["csv", "tsv", "tab"]
text_buffer = true
default = false
```

Choose **Open With → Table** to see the current unsaved buffer. **Edit as Text** releases the grid handle. Returning to the grid opens a fresh handle. The text editor retains the text, undo history, encoding, line endings and save conflict checks. This mode is incompatible with `binary = true`. Hosts predating this option reject the new manifest field.

1. On `editor.open`, return a provisional layout with at least one column. The path is a hint. Read the text from `editor.text` including for a file already open with unsaved edits.
2. Apply each `TextUpdate` to a local copy. Clear it on `reset`. Each replacement is a half-open **UTF-8 byte range** relative to the result of the preceding replacement. A snapshot can span several requests with the same revision. Reply with an empty `Effect` until `last`, then return the new layout and mark changed rows. A fresh snapshot can also follow a reload or a large edit.
3. Answer `editor.rows` from that copy. If the rows would exceed the 2 MiB limit for a reply, send a prefix. The host asks for the remainder until the page is full or you return no rows.
4. On `editor.input`, propose one undo step by returning an `Effect` with a `transaction`. Use the latest complete revision. All ranges refer to **the same original text**, in increasing order with distinct starts and no overlap. The host rejects the whole transaction if the revision changed, any range splits a character or exceeds the buffer, or the edit count falls outside 1–1024. Use the chunk protocol below for large replies.
5. Wait for the next `editor.text` to update your copy. Undo, redo, save and reload go through the text editor. Changes from undo and redo also arrive through `editor.text`. Never return a transaction in response to that method.

For example, replacing both digits in `A1,B2` in one undo step on revision 7 takes this input reply.

```json
{"transaction":{"revision":7,"edits":[{"range":{"start":1,"end":2},"text":"10"},{"range":{"start":4,"end":5},"text":"20"}]}}
```

**Full cells.** Keep row previews within 1024 bytes and show an ellipsis where text was shortened. The host advertises `OpenParams.full_cells` on open. Guard edits of shortened values when this flag is absent. Set `Layout.cell_text` to opt in. When an `edit` prompt opens on an existing value, `editor.cell-text` takes the visible `Cell` and returns a JSON string up to 1 MiB of UTF-8. Resolve the row and column through the active filter and column group. Typing starts a replacement directly. Enter sends `submit` and Shift+Enter (also Option+Enter on macOS) inserts a newline. Without the flag the host still uses the single-line preview.

If JSON escaping makes a cell submission exceed the line limit, the host sends the serialized `InputParams` as ordered `editor.input-part` requests using the same fragment format as large replies. Reset the upload at offset zero, acknowledge intermediate parts with JSON null, and process only the complete request. Return the usual input effect for the final part.

**Large replies.** Serialize the complete `editor.input` effect or cell string as JSON (64 MiB maximum). When it exceeds the 2 MiB limit for a reply, return `editors::transfer::part(&json, 0)` instead. Each part carries `offset`, `total` and `chunk`. Offsets and totals count UTF-8 bytes of the original JSON. Each fragment ends at the last character boundary within 1 MiB. Keep the reply on that handle until the host requests the last part via `editor.chunk` with the next byte offset as its numeric parameter. Discard abandoned transfers on the next input or release. The host assembles and decodes the complete response off the UI thread. A gap, duplicate, inconsistent total, timeout or stale revision leaves the buffer untouched.

**Returning from text.** With `Layout.preserve_view`, the host requests `editor.view` with `[selection, top_row]` before releasing the handle. Return an opaque string of up to 64 KiB. After the new handle accepts its initial snapshot, `editor.resume` receives this string and returns `[effect, top_row]` including the restored layout and selection. Tables keeps sort order in the text, matches records by content and duplicate occurrence, and reports a reset when the rows no longer match.

## Language tools

A package can watch the text of open files and report problems, like a linter or a spell checker. CresoEdit draws them as wavy underlines and gutter marks, shows their message on hover, lists them in **Problems: Show** (command palette) and offers their quick fixes in the editor context menu and on ⌘. / Ctrl+.. Try [TODO Lint](../crates/creso-extension-api/examples/todo_lint/main.rs), with its [manifest](../crates/creso-extension-api/examples/todo_lint/extension.toml):

```sh
cargo build --locked -p creso-extension-api --example todo_lint
python3 scripts/package-addon.py \
  crates/creso-extension-api/examples/todo_lint/extension.toml \
  target/addons --native target/debug/examples/todo_lint
```

Install the ZIP and open a Markdown, text or Rust file. `TODO` and `FIXME` notes are marked, and trailing spaces get a warning with the quick fix **Remove trailing whitespace**. Hovering the text after a note shows the extension's own Markdown hover. Typing `@` offers `TODO: ` and `FIXME: `, and **Format Document** removes trailing whitespace. Lines with a note get a flag in the gutter and the note's number after it. F12, Shift+F12 and F2 go to, list and rename a word within the file.

Declare up to 16 `[[language_tools]]` (`kind = "extension"`):

```toml
[[language_tools]]
id = "todo-lint"
files = ["md", "txt", "language:rust"]   # file extensions, language:<key> or "*", 1 to 64
text = "full"                            # or "visible" (the default)
completion = true                        # optional: answers language.complete
trigger_characters = ["@"]               # optional, up to 8 single non-word characters
formatting = true                        # optional: answers language.format
colors = true                            # optional: a color tool (see Colors below)
definition = true                        # optional: answers language.definition
references = true                        # optional: answers language.references
rename = true                            # optional: answers language.rename
decorations = true                       # optional: publishes decoration sets
```

A color tool cannot also declare `definition`, `references`, `rename` or `decorations`; declare a second tool for them.

A `full` tool receives the whole text when a file opens (files over 2 MiB are skipped) and the inserted text of every edit. A `visible` tool receives only the lines around the viewport, again after each change or scroll, and edits as ranges without text. Prefer `visible` when the tool can work line by line.

**Lifecycle.** Installing a package starts nothing. When the first matching file opens, CresoEdit starts the package's [session](#session-protocol-v1-foundation), or joins the running one, and uses the capability `language.diagnostics`, plus `language.publish`, `language.hover`, `language.completion`, `language.formatting`, `language.colors`, `language.definition`, `language.references`, `language.rename` and `language.decorations` if the package supports them. Each open file becomes a [handle](#session-protocol-v1-foundation). CresoEdit lets go of the session when the last matching file closes, the extension is disabled, or the user turns off **Settings → Editor → Extension language tools**. Serve it with `session::serve(&[language::CAPABILITY], service)` and the [language types](../crates/creso-extension-api/src/language.rs):

| Request | Parameters | Answer |
|---|---|---|
| `language.opened` | `OpenedParams`: tool id, path, project folder, language key, length, text or visible lines | `Report` |
| `language.changed` | `ChangedParams`: edits in order, new length, visible lines | `Report` |
| `language.saved` | `SavedParams { path }` | `Report` |
| `language.closed` | none | anything |
| `language.hover` | `HoverParams { offset }` (only with `language.hover`) | `null` or `Hover { text, markdown }`, at most 8 KiB |

Every request carries the file's handle and revision. CresoEdit combines edits and sends at most one message per file every 150 ms; a `language.saved` right after an edit follows the waiting `language.changed`. A `Report` holds all problems of the file at that revision, or `diagnostics: null` to keep the current ones. Reports for an older revision are dropped, and until a new one arrives, edits move the shown problems along with the text. Ranges are UTF-8 byte offsets on character boundaries.

**Problems that take longer.** Answer `language.opened`, `language.changed` and `language.saved` at once: while CresoEdit waits for a report, it sends no newer text to your tool. A tool that needs more time, or whose problems come from another program, answers with `Report::default()`, which keeps the current problems, and sends the real report later with `Notifier::publish(handle, revision, &report)`, from any thread and as often as it likes. Pass the revision of the text the report is about. If the user typed on, CresoEdit moves the problems along with those edits, up to a few revisions back. Hover, completion, formatting and navigation requests are never waited for in order, so [defer](#answering-later-and-reporting-on-your-own) them while you wait for something.

[LSP Bridge](../crates/creso-extension-api/examples/lsp_bridge/main.rs), with its [manifest](../crates/creso-extension-api/examples/lsp_bridge/extension.toml), does both: it connects a language server, `clangd` by default, and brings its problems, hover text, completions, definitions and references into the editor. Build it like TODO Lint and open a C or C++ file of a project. To use another server, change `files` and the default of the `server` setting.

A report has at most 1024 problems. Each has a range, a severity (`error`, `warning`, `info` or `hint`), a message of at most 1024 bytes, an optional code of at most 64 bytes, and up to 8 fixes. A fix has a title (at most 128 bytes) and up to 64 sorted, non-overlapping text replacements. CresoEdit applies a fix as one undo step, and only while the file is still at the revision of the report; after an edit, the fix waits for the next report. A report that breaks a limit or a request that fails ends the tool for that file until the file is opened again. If the process crashes, CresoEdit removes its problems from every file, and the tool stays stopped until the extension is disabled and enabled again or updated.

**Completion.** A tool with `completion = true` whose session negotiates `language.completion` is asked when the completion popup opens: while typing a word, on **Show Completions**, or after typing one of its `trigger_characters`. `language.complete` carries `CompleteParams`: tool id, path, language key, cursor offset, document length, the cursor's line (at most 4 KiB around the cursor) with its start offset, and the trigger character. The answer is `null` or `Completions { items }` with at most 200 items. An item has a `label` (one line, at most 256 bytes), an optional `detail` (shown next to the label, the extension name by default), an optional plain `insert` text (the label by default, at most 4 KiB), an optional `cursor` byte offset into that text, and an optional `replace` range that contains the cursor (the word before the cursor by default). Snippet syntax is not interpreted. Items appear below CresoEdit's own suggestions, and labels CresoEdit already shows are skipped. The popup waits at most 300 ms; a request is cancelled when the user keeps typing, and late answers are dropped. Answer quickly from state you already have.

**Formatting.** A tool with `formatting = true` whose session negotiates `language.formatting` appears as a formatter for its file types in **Settings → Editor → Formatters**. Format Document and Format on save use it when the user picked it there, or when it is the only formatter for the language (a built-in formatter stays the default until the user picks an extension; several extension formatters without a pick ask the user to choose). `language.format` carries `FormatParams`: tool id, path, language key, the whole text (at most 2 MiB), tab size and whether the editor indents with tabs. The answer is `null` (nothing to change) or `Formatted` with either the whole new `text` or sorted, non-overlapping `edits` relative to the request's text. CresoEdit applies the result as one undo step, only if the file did not change meanwhile, and keeps the selection on the same line and column. Format Document waits up to 15 s, Format on save up to 3 s.

Completion and formatting requests carry the file's handle and revision when the file is open with the same extension, after the waiting edits were sent; otherwise they carry no handle, and the session started for them stays up until the extension or the feature is turned off. A slow request does not hold up the others if you [defer](#answering-later-and-reporting-on-your-own) it.

**Colors.** A tool with `colors = true` reports color literals, and CresoEdit draws a swatch before each one in the visible lines, shows the color under the cursor in the status bar and opens a color picker on a click or **Edit Color Under Cursor**. The [Color Picker](https://github.com/cresohq/cresoedit-extensions/blob/main/extensions/color-picker/src/main.rs) is one ([manifest](https://github.com/cresohq/cresoedit-extensions/blob/main/extensions/color-picker/extension.toml)). A color tool follows a file next to a problem tool, but only while **Settings → Editor → Color picker file extensions** allows its type (empty allows every file); `files = ["*"]` matches every file, so the user's list decides. No session starts while no allowed file is open. Declare `language.colors` next to `language.diagnostics` and answer every report with `Report::colors(...)`: `colors` holds every literal of the file at the request's revision, at most 8192, sorted and non-overlapping, each a non-empty range of at most 16 KiB with `rgba` bytes. `colors: null` keeps the current ones. Until the next report, an edit moves the colors after it and hides the ones it touches. CresoEdit redraws only when a report changes the colors, so reporting the same list after every edit costs nothing. Problems from a color tool are ignored; declare a second tool for them. The Color Picker reports no colors for files over 512 KiB.

When the user picks a color, `language.format-color` carries `FormatColorParams { tool, literal, rgba }` with the literal's exact text. Answer `null` when it is no literal you know, or `FormattedColor { text }` in the literal's notation (one line, at most 16 KiB). CresoEdit replaces the literal as one undo step, only while the file is still at the revision of the request.

**Navigation.** Tools with `definition`, `references` or `rename` whose session negotiates the matching capability are asked only when the user runs the command, after the waiting edits were sent; the request carries the file's handle and revision. `language.definition` and `language.references` carry `PositionParams { tool, path, offset }` and are answered with `null` or `Locations { items, origin }`: each location is a `path` (absolute or `ssh://host/path`) and a byte `range` in that file as it is on disk, or as CresoEdit sent it for files open with the tool. `origin` is the range of the symbol under the cursor, underlined while ⌘ (Ctrl on Linux) is held; the word at the offset by default. Answers hold at most 10,000 locations.

- **Go to Definition** (F12, ⌘-click / Ctrl-click) waits at most 1.5 s. An answer with one location jumps there, several open the definition picker. `null`, an empty list, an error or a timeout fall back to CresoEdit's own symbol index without a message. While ⌘ is held, CresoEdit waits for the pointer to rest before it asks, and asks about one position once per revision.
- **Find References** (Shift+F12, editor context menu, command palette) lists the locations grouped by file, with the text of each line. A click opens the location.
- **Rename Symbol** (F2, editor context menu) asks for the new name, then sends `language.rename` with `RenameParams { tool, path, offset, new_name }`. Answer `null` when there is nothing to rename, an error with a message for the user (shown as is), or `WorkspaceEdit { files }`: per file a `path`, sorted non-overlapping `edits`, and for files open with your tool the `revision` of its last request. At most 500 files and 5,000 edits. CresoEdit shows a preview with the files and their changes. On **Apply**, it edits open files as one undo step each and saves nothing; if a file changed since the given revision, or an open file that your tool does not follow has unsaved changes, it applies nothing and says so. Closed files are written on disk only after the preview, and only if they did not change since the preview read them.

**Decorations.** A tool with `decorations = true` can mark up text without reporting problems. Reports carry `decorations`: decoration sets for the file at the request's revision, each with an `id`, an optional `title` for menus (at most 48 bytes), a `kind` and its `items`:

| `kind` | Item |
|---|---|
| `gutter` | `line` (zero-based), `icon` (`circle`, `check`, `cross`, `warning`, `info`, `star`, `bookmark`, `flag`, `bug`, `lightbulb`, `plus`, `minus`), `tone`, optional `tooltip` and `id` |
| `background` | non-empty `range` and `tone`, drawn faintly behind the text |
| `underline` | non-empty `range`, `tone` and `style` (`solid`, `dotted` or `wavy`; dotted is drawn as a faint line) |
| `inline_hint` | `offset`, `text` (one line, at most 64 bytes), `side` (`after`: it follows the text before the offset, like a type; `before`: it precedes the text at the offset, like a parameter name), `tone`, optional `tooltip` and `id` |

`OpenedParams.decorations` is false while **Settings → Editor → Extension decorations** is off, so you can skip computing them; when the user changes the setting, CresoEdit opens the file with your tool again. Tones are theme colors: `success`, `warning`, `error`, `info`, `muted` and `accent`. A published set replaces the set with the same id, an empty set removes it, and sets the report does not name stay; `decorations: null` keeps them all. At most 8 sets per extension and file and 10,000 items per set. Until a newer report arrives, edits move the items with the text; sets of an older revision are dropped. CresoEdit draws only the items in the visible lines. Inline hints are not part of the text: the cursor, selections and copied text skip them, and soft wrap does not account for them.

A set with `command` names one of the package's `[[commands]]`: clicking one of its gutter icons or hints with an `id` runs that command with `Event::Command { item: Some(id), .. }`. Users turn the feature off in **Settings → Editor → Extension decorations**, and single sets off in the status bar's context menu; `OpenedParams.hidden_decorations` lists the sets turned off, so you can skip them.

## Color themes

A package with `kind = "theme"` adds color themes and no code: there is no executable, no process, and no `platform`. The archive holds `extension.toml` and the theme files it lists, nothing else:

```toml
id = "your-name.night-themes"
name = "Night Themes"
description = "Two dark themes."
version = "1.0.0"
api_version = 1
kind = "theme"

[[themes]]
file = "themes/night.json"       # up to 16 files, relative paths ending in .json

[[themes]]
file = "themes/dusk.json"
```

Each file uses the format of user themes and CresoEdit's built-in themes ([`crates/creso-ui/themes/*.json`](../crates/creso-ui/themes)), described field by field, with the editor and syntax colors under `highlight` and the defaults for missing values, in [Color themes](user/themes.md) (the `themes` topic of `get_doc`). A package adds these limits: up to 16 themes per file, a `name` that is unique in the file and at most 64 bytes, a `mode` (`light` or `dark`), and `colors` with `background` and `foreground`, where every `colors` value must be a `#RRGGBB` or `#RRGGBBAA` string. A `highlight` needs a `syntax` object, or the theme is skipped when it loads. Set `highlight.editor.background` and the `highlight.syntax` colors: without `highlight`, the editor and its syntax colors come from Creso One Dark or Creso Daylight.

CresoEdit checks the structure when the package is installed and refuses an invalid or incomplete theme with an error naming the file and the problem; a theme that still fails to load later is skipped and logged, and never affects the rest of the UI. Installed themes appear in the theme picker next to the built-in ones with an **Extension** badge, and use the existing theme setting. They are read on first use: nothing is read for packages that are off, and when the package is disabled or removed its themes disappear and a selected one falls back to the default theme (choosing the package again brings it back).

Theme packages follow the same version and catalog rules as other packages. They are listed under `themes` in the signed catalog, so older CresoEdit versions ignore them, and they are submitted like [other extensions](#publish-your-extension): the submission points to the folder with `extension.toml` and the theme files, which needs no `Cargo.toml` and no build, and the maintainer reviews the files at that commit. The API version for this kind is `1`.

## Settings

A package with `kind = "extension"` can declare up to 32 settings. Users change them under **Settings → Extensions**, and CresoEdit sends the values with every request. Project Statistics declares one:

```toml
[[settings]]
id = "skip-generated"
title = "Skip generated folders"
description = "Leave .git, target, node_modules and dist out of the counts"
type = "boolean"
default = true
scope = "project"
```

| Field | Meaning |
|---|---|
| `id` | Lowercase letters, digits and hyphens, at most 64 bytes. The key of the value. |
| `title`, `description` | One line each, at most 100 and 500 bytes. |
| `type` | `boolean`, `string` (one line, at most 4096 bytes), `number` (optional `min` and `max`), `choice` (1 to 32 `options`) or `secret`. |
| `default` | Value while the user set none. Must match the type and limits. Not allowed for secrets. Without a default, the value is missing until the user sets one. |
| `scope` | `global` (the default) or `project`: the user can override the global value in the open project. Secrets are always global. |

CresoEdit rejects an invalid schema at install and names the setting. Settings of type `secret` show a masked field with **Set** and **Clear** and never display the stored value. They are kept in `extension-credentials/<id>/<setting>` in CresoEdit's configuration folder, readable by your user only, and never in `config.toml` or logs. A package with `credential_help` cannot declare secrets.

**Values.** Every request to a package without a session carries a `settings` object with the effective values: the project override, then the global value, then the default. Stored secrets are included. Read them with `extension::run_with_settings`:

```rust
creso_extension_api::extension::run_with_settings(|event, settings| {
    let verbose = settings.bool("verbose").unwrap_or(false);
    let token = settings.secret("token"); // `Secret`, hidden in `Debug`
    // …
})
```

Sessions receive the values in `hello`. When the user changes a value, running sessions get a `settings_changed` message in order with the requests; `Context::settings()` always returns the current values, and `Service::settings_changed` lets a view refresh itself. Packages without a session see the new values on the next action. Packages without settings receive no `settings` field. Build a package that declares settings with the current SDK: older SDKs end the session on `settings_changed`. Removing a package deletes its stored values and secrets after a confirmation.

## Execution targets

An enabled native extension can offer a destination for new agent chats in a local repository.
The [worktree example](../crates/creso-extension-api/examples/worktree_target) uses Git and a temporary directory.
Build with `cargo build -p creso-extension-api --example worktree_target`.
Copy the manifest and the resulting binary into an empty folder, naming the binary
`plugin`. Set `platform` to your platform and use **Settings → Extensions → ⋯ → Load Extension Folder…**.
Worktrees share repository metadata. They provide no security boundary.

```toml
[[execution_targets]]
id = "worktree"
name = "Temporary worktree"
description = "Run in a separate checkout."
```

Use the SDK's `targets` module. Each chat starts a session of its own with purpose `target.<nonce>`
and required capability `agent.targets`; it shares no state with the package's other parts. The host sends these requests.

- `prepare` takes `Prepare { id, repository, base, chat_id }`. Start from the exact HEAD
  commit without copying local edits. Report progress through `Context::progress`.
  Return `Prepared { location, url, branch }` with an absolute directory outside the
  project or an `ssh://host/path` on a connected host, an absolute local Git path or
  SSH URL and a short branch name.
- `status` returns `Status { state, message }` with state `preparing`, `ready`, `lost`
  or `ended`. Finish preparation before answering prepare. Send `notifier.refresh("status")`
  whenever availability changes. The host checks after preparation and on notifications.
  On explicit review it sends `{"review":true}` so you can publish outstanding changes
  before the host fetches the branch. The example stages non-ignored files in the temporary
  checkout and creates a snapshot with the repository's configured Git identity.
- `teardown` takes and returns null. Release resources on close, End target or quit.
  Also clean up on shutdown or EOF. Restoring a saved transcript grants no execution access.

Review fetches into `refs/creso/targets/<chat-id>`. Apply uses Git three-way apply,
which stages the result and leaves conflicts for resolution. Create branch keeps the
reviewed commit as `target/<chat-id>` without switching. Discard drops the review ref.
Review before ending a temporary target, as teardown can remove the checkout.

## MCP servers

A package with `kind = "extension"` can offer up to 8 MCP servers to agent chats. CresoEdit is no MCP client: it lists the servers under **Settings → Extensions** with an **On**/**Off** choice each, **off** until the user turns one on. From then on, every new chat of every agent (Claude, Codex, Cursor and the other ACP agents) is started with the server, and the agent's CLI starts it and calls its tools. The chat names the servers it got (`MCP: Word Tools`). Running chats keep the servers they started with; after a change they say that new chats use the new ones. Disabling or removing the extension takes its servers out of new chats. Nothing runs while no server is on. Chats of projects on an SSH host get no extension servers: their agent runs on the host, where the extension's executable does not exist.

The [Word Tools example](../crates/creso-extension-api/examples/word_tools) offers one tool:

```toml
[[settings]]
id = "max-words"
title = "Longest text"
type = "number"
default = 10000

[[mcp_servers]]
id = "words"
name = "Word Tools"
description = "Counts the words of a text"
args = ["mcp"]
env = { WORD_TOOLS_MAX = { setting = "max-words" } }
```

| Field | Meaning |
|---|---|
| `id` | Lowercase letters, digits and hyphens, at most 64 bytes. The user's choice is stored under it, and the agent sees the server as `<package>_<id>` (`word_tools_words`). |
| `name`, `description` | One line each, at most 100 and 500 bytes. Shown on the Settings page; `name` also in the chat. |
| `command` | Optional program name such as `npx` or `uvx`, without a path, that the agent finds in its `PATH`. Without it the agent starts the extension's own executable. |
| `args` | Up to 32 arguments, one line and at most 1024 bytes each. |
| `env` | Up to 16 uppercase variables: fixed text (`MODE = "read"`) or a setting of the package (`TOKEN = { setting = "token" }`). Numbers and booleans are spelled out; a setting without a value leaves the variable out. Project overrides apply to chats of that project. |

Settings of type `secret` work too: the value goes only to the agent that starts the server and never into CresoEdit's logs or chat files. The server speaks MCP over stdin and stdout. `creso_extension_api::mcp::serve` answers `initialize`, `ping`, `tools/list` and `tools/call` for a list of tools:

```rust
use creso_extension_api::mcp::{self, Tool, ToolResult};

let tools = [Tool::new("count_words", "Counts words.", schema)];
mcp::serve("word-tools", "1.0.0", &tools, |_name, arguments| ToolResult::text("3 words"))
```

## Environment

Extension processes start with an empty environment. List the variables a command or view process needs, for example for a CLI that reads its sign-in from the home folder:

```toml
environment = ["HOME", "PATH", "SSH_AUTH_SOCK"]
```

Names are uppercase, at most 16 per package. Each variable is passed only when it is set for CresoEdit. `PATH` is CresoEdit's search path, which also covers Homebrew and `~/.local/bin` when the app was started from the desktop. This list is no sandbox: it only keeps the default small and shows the need in the manifest. Document sidebars keep an empty environment. On Windows every extension process, document sidebars included, also gets `SystemRoot`, `SystemDrive`, `windir`, `TEMP`, and `TMP`, which Windows itself expects (without them temporary files point at the Windows folder and network calls can fail).

## Capabilities

Declare what your extension can do besides working on the document CresoEdit opens with it. CresoEdit shows the declaration in the trust dialog (**Install Trusted Native ZIP…**, **Install from URL…**, installing from the catalog) and in the details under **Settings → Extensions**, together with the commands, views, editors, document search and language tools the extension adds:

```toml
[capabilities]
processes = ["gh", "git"]          # programs it starts
network = "api.github.com"          # network access
files = "caches results in the cache folder"   # files besides the opened document
secrets = true                      # stored tokens or passwords
```

Each key is optional and takes `true`, `false` (the same as leaving it out), a reason of at most 100 bytes on one line, or a list of 1 to 8 entries of at most 64 bytes each. An empty `[capabilities]` table says the extension needs nothing beyond the opened document; without the table, CresoEdit says the extension does not declare what it can do. Only native packages may declare capabilities.

The declaration is information, not a sandbox: native extensions run with your user permissions, and the dialog says so. CresoEdit adds what it can tell from the manifest itself: `credential_help` and settings of type `secret` imply `secrets`, marked **(not declared)** when the table does not list it. An update is never installed silently when it adds a capability, a new entry (for example another program), or `true` where entries were listed, when it drops the `[capabilities]` table, or when it turns a package that ran no native code into a native one: CresoEdit asks again and marks what changed. A first declaration by an extension that had none only narrows what it said before, so it does not ask.

## Testing your extension

Unit tests can call your `Service` directly or run it with `session::serve_io`. To test the program you ship, use the SDK's test host: it starts the executable, does the handshake and speaks the session protocol like CresoEdit, with the same checks, message limits and transfers in parts. No CresoEdit is needed. Turn it on for tests:

```toml
[dev-dependencies]
creso-extension-api = { version = "1.2.0", features = ["testing"] }
```

```rust
use creso_extension_api::editors::{Input, Selection};
use creso_extension_api::testing::TestEditors;

#[test]
fn edits_survive_a_crash() -> Result<(), Box<dyn std::error::Error>> {
    let editors = TestEditors::new(env!("CARGO_BIN_EXE_my-extension")).with_recovery();
    let (document, _) = editors.open("grid", "tests/data.csv")?;
    document.input(Input::text("a"), Selection::default(), 10)?;
    let recovery = document.recovery().ok_or("no recovery")?;
    editors.kill();
    let (_, layout) = editors.reopen("grid", "tests/data.csv", &recovery)?;
    assert!(layout.dirty);
    Ok(())
}
```

`with_text_buffer` and `with_canvas` match `text_buffer = true` and `surface = "canvas"` of the manifest. [`TestSession`](../crates/creso-extension-api/src/testing/session.rs) sends any request, for views, language tools and commands, and collects dialogs and notifications. The test host does not limit memory or message rates, does not read `extension.toml`, and passes on the whole environment, so also try the extension once in CresoEdit.

## Compatibility

The general extension API (`extension::VERSION`) and the session protocol (`session::VERSION`) are **stable from version 1 on** under the **N-1 rule**: a breaking change keeps an adapter for exactly the previous version (`N - 1`), and the next breaking change deletes it. Extensions built for the current version always take the direct path with no translation or extra allocation.

The SDK crate has its own [semver](https://semver.org) version, independent of the app, and it describes the Rust API, not the protocol. A raised `extension::VERSION` or `session::VERSION` is always a new major release. A compatible protocol addition is a minor release: a new field of a non-exhaustive struct or a new variant of a non-exhaustive enum keeps your code compiling. Only changes to the fixed parts need a major release: the fields of variants your extension builds, the few types kept exhaustive, and removed, renamed or retyped items. CI compares the public API with the last version on crates.io (`cargo-semver-checks`) and fails when a breaking change comes without the matching version bump.

**Building and matching SDK types.** The SDK's public structs and enums are `#[non_exhaustive]`, so later versions can add fields and variants in a minor release. Build structs with their constructors and `with_…` methods instead of struct literals, for example `Diagnostic::new(range, Severity::Warning, "Unused").with_code("unused")` or `editors::Effect::new().with_dirty(true)`; the fields stay public, so you can read them and assign them on an existing value. Patterns that take a struct apart need `..`, and a `match` on an SDK enum needs a `_` arm: answer an unknown event, input or action the way you answer one you do not handle. Variants CresoEdit sends, such as the events of `extension::Event` and the editor input of `editors::Input`, are non-exhaustive and may gain fields: match them with `..` and build them in tests with their constructors (`Event::command("id").with_selection(…)`, `editors::Input::key("enter", modifiers)`). Variants your extension builds, such as `extension::Effect::Message { text }`, keep their fields fixed: new data arrives as a new variant or as a field of a non-exhaustive struct. Small value types that are complete by nature stay exhaustive and can be built with literals: `editors::Cell`, `PageSize`, `CanvasPoint`, `Region`, `session::Handle` and `dialog::DialogError`, and the enums `language::Severity` and `decorations::HintSide`.

`api_version` in `extension.toml` names the version of the general extension API (`kind = "extension"`, [`extension::VERSION`](../crates/creso-extension-api/src/extension.rs)) the package was built for.

- **Additive changes keep the version.** New optional fields, new effects, new dialog kinds and new optional manifest options do not change `VERSION`. An extension built against an older SDK ignores fields it does not know. New events, new document actions and new kinds of dialog answers are additive only when the host sends them just to extensions that declare the contribution or option that asks for them, because an older SDK cannot decode a variant it does not know. The SDK marks the version each type of the general API first appeared in (`Since API 1.`).
- **Breaking changes bump the version and keep one previous adapter (N-1).** Renaming or removing a field or manifest key, changing its type or meaning, sending a new variant to extensions that did not ask for it, lowering a limit, or changing what the host accepts in reply raises `VERSION` by one. Keep one adapter for `VERSION - 1` in `compat.rs` with recorded fixtures in `compat/fixtures/v<N>/`, and delete any older adapter so `OLDEST_EXTENSION_API` stays at `VERSION - 1` (from version 1 on). Update the SDK's examples in the same PR. CresoEdit's own extensions follow when the SDK is on crates.io.
- **Session protocol (N-1).** Views, editors, canvases, panels and language tools use [session messages](#session-protocol-v1-foundation) and have their own number, `session::VERSION`, independent of `extension::VERSION`. The same N-1 rule applies: additive changes keep it, breaking changes bump it by one, keep an adapter for `VERSION - 1` in `compat/session.rs` with recordings under `compat/fixtures/session-v<N>/`, and delete any older adapter (`OLDEST_SESSION_API` moves to `VERSION - 1`). CresoEdit starts a session with `hello` naming the version it speaks and accepts any `ready` version in `compat::session::SUPPORTED_SESSION_APIS` that is not newer than the `hello`. Messages for the current version pass straight through without translation or copying.
- **An extension on an older CresoEdit.** The capabilities in the handshake name what both sides support, so check them (`Service::start`, `Notifier::supports`) before you use something optional. When your extension cannot work without a newer CresoEdit, set `min_editor = "4.0.0"` in `extension.toml`: an older CresoEdit then refuses the package and says which version it needs, instead of failing later. CresoEdit 3.8.0 and older do not know the key and ignore it. Development folders ignore it.

The [compatibility tests](../crates/creso-extensions/src/addons/extension/compat/tests.rs) compare both protocols (including the session messages and the view, editor and language payloads) against `compat/schema.json`. Check manifest keys and limits such as `MAX_LABEL` separately. Register new session method payloads in `extension::schema` because the message envelopes carry them as arbitrary JSON. After reviewing the change and updating versions, regenerate the snapshot with `CRESO_UPDATE_EXTENSION_SCHEMA=1 cargo test -p creso-extensions protocol_schema`.

## Scope

Packages can handle discrete commands, whole virtual text documents, live views, custom grid editors and [language tools](#language-tools). They can declare [settings](#settings), offer [MCP servers](#mcp-servers) to agent chats, and provide [execution targets](#execution-targets) for them. The editor owns UI rendering, focus, document revisions and undo. Extensions supply behavior and data through typed operations.
