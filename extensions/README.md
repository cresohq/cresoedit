# CresoEdit extensions

Start with [Build a Rust extension](../docs/extension-api.md) to add commands, status buttons and a searchable document sidebar in one native ZIP.

## Install extensions

Open **Extensions** in the sidebar to search, install, update, disable, or remove add-ons. Use **Install ZIP…** to try a package you built yourself. Installed packages remain available offline.

The Color Picker is a standalone extension and ships with the macOS app as a ZIP. The ZIP contains `extension.toml` and the Rust executable `plugin`. The program detects color literals and formats replacement values. CresoEdit shows the color swatches and the native dialog, then applies the change to the matching document revision. The command appears under **Quick Open → `>Color Picker`**. Language extensions appear in the same list — for example `type:language python` or `.py`. `type:extension` shows the remaining extensions. **Settings → Languages** opens the filtered Extensions view.

Build the standalone package with `./scripts/package-color-picker.sh`, then choose the ZIP from `target/addons` under **Extensions → Install Trusted Native ZIP…**. The Color Picker runs with your user permissions. Packages from the online catalog are verified against the signed catalog before install.

The [versioned color API](../crates/creso-extension-api/src/color.rs) exchanges jobs as JSON on standard input. `scan` returns RGBA values and UTF-8 byte ranges. `format` receives the original literal and the new RGBA value. The add-on returns the formatted text.

## Install Image Editor

Build the standalone ZIP with `./scripts/package-image-editor.sh`, then install it from
`target/addons` using **Extensions → Install Trusted Native ZIP…**. Open a PNG or JPEG,
choose **Crop**, drag the edges or corners inward from the full-size frame, and use
**Save Copy…** to create a new file in the original format. With **Annotate**, choose
an arrow, rectangle, or circle and a color, then drag to add each shape. **Undo**
removes the last shape. Choose **Resize & Compress** to set the output as a percentage of the
original dimensions. At 100%, only the encoding changes. JPEG has a quality slider, and
PNG copies use lossless compression. The status bar shows both file sizes after export.
Use a new filename to keep the original and any existing copies.

Image tools use the [versioned image API](../crates/creso-extension-api/src/image.rs).
The `image-tool` manifest declares `image_formats` and the commands that appear in the
image toolbar. The trusted native program prepares a preview from a temporary snapshot,
then receives a command and its input. Crop commands receive a rectangle in the oriented
image's pixel coordinates. With API version 2, a command declaring `image_mode = "resize"`
receives percentage scale and optional JPEG quality. API version 3 adds
`image_annotations = true`, whose commands receive a list of colored shapes.
CresoEdit runs both operations in the background and publishes the result to the chosen
destination.

## Install PDF Viewer

Install **PDF Viewer** under **Extensions** (search for `pdf`). To try a build of your own, run
`./scripts/package-pdf-viewer.sh`, then choose the ZIP from `target/addons` under
**Extensions → Install Trusted Native ZIP…**. A `.pdf` file then opens in its own tab. Scroll,
zoom with ⌘+ and ⌘− (⌘0 fits the page width), and type a page number in the toolbar to jump
there. Drag across text to select it, ⌘C copies it, ⌘A selects the whole document, and ⌘F
searches. **Pages** shows thumbnails: rotate, delete, or drag pages into a new order, and
⌘-click or Shift-click to change several at once. Select text and choose **Highlight** to mark
it; click a new highlight and press Delete to remove it again. ⌘S saves the changes into the
file and **Save As…** writes a copy. Without the extension, a PDF tab offers a button that opens
this view.

PDF Viewer is a `paged-document` extension: one long-lived process per open PDF that speaks the
[versioned paged-document API](../crates/creso-extension-api/src/paged.rs) as JSON lines and
renders pages into files owned by CresoEdit. Only one installed extension can open a given
format. The package contains PDFium; [its README](pdf-viewer/README.md) explains where that
build comes from and how it is verified.

## Install Hex Editor

Install **Hex Editor** under **Extensions** (search for `hex`). To try a build of your own, run
`./scripts/package-hex-editor.sh`, then choose the ZIP from `target/addons` under
**Extensions → Install ZIP…**. Files that look binary and that no other tab type recognizes
(images, PDFs, and videos keep their own tabs) then open as hex, and **Open With → Hex Editor**
in the Explorer and tab context menus opens any local file that way.

The tab shows offsets, hex bytes, and printable characters side by side. Arrow keys, Page Up and
Page Down, Home and End move the cursor (Shift selects), ⌘↑ and ⌘↓ jump to the start and end,
Tab switches between the hex and text columns, ⌘G goes to an offset (decimal, `0x1F`, or `1Fh`),
and ⌘F searches for hex bytes or text (**Text** and **Aa** in the toolbar switch the query to
text and match case). Typing overwrites bytes; the Insert key or the toolbar button switches to
inserting, and Backspace and Delete remove bytes. ⌘Z and ⌘⇧Z undo and redo, ⌘S saves, and
**Save As…** writes a copy. Bytes you did not change are written back exactly.
If another program rewrites the file in place or appends to it, Hex Editor can no longer
verify the original bytes and blocks overwriting. Choose **Reload…** and confirm **Discard
Edits and Reload** to read the current file, or **Cancel** to keep your edits in memory.

Hex Editor is a regular `extension` with one custom editor (`ui.editors`, `binary = true`): a
native process reads only the rows on screen and keeps edits in a piece list
(`creso_core::hex`), so large files open at once. Without it, opening a binary file shows a
hint in the status bar with a link to it; nothing is installed for you. Early `hex-editor`
packages, which turned on a hex editor built into CresoEdit, are reported as retired.

## Install Creso Tables

Install **Creso Tables** under **Extensions** (search for `csv`). To try a build of your own, run
`./scripts/package-tables.sh`, then choose the ZIP from `target/addons` under
**Extensions → Install ZIP…**. CSV and TSV files (`.csv`, `.tsv`, `.tab`) then open as a table;
**Edit as Text** in the toolbar and **Tables: Toggle Table View** in the command palette switch
between the table and the text editor for that tab. Both show the same text, including unsaved
changes.

The delimiter (comma, semicolon, tab, or pipe) is detected and can be changed in the toolbar, as
can whether the first row names the columns. Arrow keys, Page Up and Page Down, Home and End, Tab
and Shift+Tab move between cells (Shift selects), Enter or F2 edits a cell, typing replaces it,
and Backspace or Delete clears the selection. ⌘C copies the selected cells as tab-separated
text, ⌘X cuts, ⌘V pastes a block (one value fills the selection), ⌘Z and ⌘⇧Z undo and redo, and
⌘F finds a cell. The toolbar adds and deletes rows and columns, sorts by the active column (one
undo step), and filters the rows; hidden rows stay in the file. Cell values are kept as written
(leading zeros, long numbers, and formula-like text are never converted), quotes are added only
where a value needs them, and the file keeps its encoding and line endings when saved.

Excel workbooks (`.xlsx`, `.xlsm`) open in the same grid, one tab per sheet under it. The bar
above the grid shows the active cell and its content (formulas as written). Typing sets numbers,
`TRUE`/`FALSE`, dates (`2026-12-13`), or formulas (`=…`); a leading `'` keeps the text as written.
The toolbar sets bold, italic, and underline, sorts, inserts and adds rows, and filters. Saving
rewrites only the sheets you changed and keeps every other part of the file byte for byte.
Formulas are never recalculated; Excel does that when it opens the saved file. Changes that could
break references (for example sorting rows that formulas, tables, or merged cells point at) are
refused with the reason, and protected or Strict Open XML workbooks open read-only. Legacy `.xls`
files open read-only.

Creso Tables is a `tables` extension: the package holds only `extension.toml`, and the table view
is built into CresoEdit, so it runs no code of its own. Without the extension, CSV and TSV files
open in the text editor as before. The catalog lists it in its own signed `tables` field so older
CresoEdit clients skip it.

### Try the standalone CSV and TSV preview

Build the [native preview](tables/preview.toml) locally to try the
[shared text buffer API](../docs/extension-api.md#text-buffer-editors).

```sh
cargo build --locked -p creso-tables
python3 scripts/package-addon.py extensions/tables/preview.toml target/addons --native target/debug/creso-tables
```

Install the ZIP with **Extensions → Install Trusted Native ZIP…** and choose
**Open With → Table (Creso Tables Preview)** on a local CSV or TSV file.
Use **Edit as Text** to switch back and undo a table edit. The preview has its
own ID and leaves the default editor unchanged. Workbooks still use Creso Tables.
For fields over 1024 bytes or with line breaks, use paste or edit the text directly.

## Install GitHub Stars

Install **GitHub Stars** under **Extensions** (search for `stars`). To try a build of your own, run
`./scripts/package-github-stars.sh`, then choose the ZIP from `target/addons` under
**Extensions → Install Trusted Native ZIP…**. In a project with a GitHub remote, the status bar
then shows a star and the repository's current star count; the tooltip has the exact number. The
repository comes from the project's Git remotes, chosen like `gh` does: a default set with
`gh repo set-default` first, then the remotes `upstream`, `github`, and `origin`. HTTPS and SSH
remotes on github.com both work. In an SSH project the remotes are read with `ssh` in batch mode,
so the badge appears only for hosts that accept your key without a prompt.

The count is read with `gh api` (the GitHub CLI must be installed and signed in) when the badge
first appears and about every ten minutes while it is visible. Right-click the status bar and
untick **GitHub Stars** to hide it for the open project; other projects keep their own choice.

GitHub Stars is a regular Rust extension ([source](github-stars/src/main.rs)): one status view
served over the session protocol. CresoEdit starts its program only while the badge is visible
and stops it when the badge is hidden, the project has no GitHub remote, or the extension is
disabled. Packages from before version 2.0.0 turned on a badge built into the editor; they are
listed as no longer supported until you install the current version.

## Install Joplin

Install **Joplin** under **Extensions**. The signed package uses the same local account and Web Clipper token as a manually installed build. Then open the Joplin icon in the sidebar.

For development you can also install Joplin locally.

1. In CresoEdit open **Extensions → Open extensions folder**. On macOS the folder is `~/Library/Application Support/cresoedit/extensions`.
2. From the CresoEdit repository run `bash scripts/package-joplin-extension.sh`. Copy the generated folder `target/extensions/creso.joplin` into the opened extensions folder.
3. In CresoEdit under **Extensions**, click **Reload extensions**. The Joplin icon appears next to Search and Git.
4. In Joplin Desktop, enable the Web Clipper service. Copy the authorization token from the Web Clipper settings into the Joplin panel in CresoEdit and click **Connect**.

Pick a notebook or enter a search query and press Enter. Clicking a note opens its text as an editor tab. Saving follows the IDE setting **Instant autosave** (otherwise `⌘S`). Joplin Desktop must be running and handles sync. If the note text changed in Joplin since you opened it, CresoEdit reports a conflict and keeps your local edits in the tab.

## Develop local document providers

A package is a directory whose name matches the `id` in `extension.toml`. That file names an executable inside the same package. Only install packages from sources you trust. Their programs run with your user permissions once you use the panel.

```toml
id = "example.notes"
name = "Notes"
api_version = 1
executable = "example-notes"
icon = "notebook"
search_placeholder = "Search notes…"
```

`icon` accepts `puzzle` (default) or `notebook`. `search_placeholder` shows a search field. Optionally, `credential_help` shows a connection form with that help text. After a successful check, CresoEdit stores the token in the user config directory in a separate file with private permissions on macOS and passes it on standard input.

On each launch the program reads one JSON request from `stdin`, writes one JSON response to `stdout`, and exits. For example, this request loads the first page of the panel:

```json
{"action":{"type":"list","parent":null,"query":"","page":1}}
```

```json
{"type":"list","items":[{"id":"welcome","label":"Welcome","kind":"document"}],"has_more":false}
```

- `list` returns folders (`folder`) and documents (`document`). When navigating, `parent` holds the folder id. Page numbers start at 1.
- `open` takes an `id` and returns `document` with `title`, `language` (file extension such as `md`), `text`, and `revision`.
- `save` takes `id`, `text`, and the last-read `revision`. The `saved` response includes the new `revision`.
- `error` includes a `message`. With `needs_credentials: true`, CresoEdit opens the connection form.

The Joplin package is a working Rust reference for the [protocol](../crates/creso-extension-api/src/protocol.rs).


## Develop Wasm extensions

Create a ZIP with `extension.toml` and `plugin.wasm` at the root. The package version follows SemVer. `api_version` describes the matching interface.

```toml
id = "example.greeting"
name = "Greeting"
description = "Inserts a greeting."
version = "1.0.0"
api_version = 1
kind = "editor"
editor_access = "edit-selection"

[[commands]]
id = "insert"
label = "Insert Greeting"
```

`editor_access` defaults to `none`. With `read-selection`, the add-on receives the selection and language of the active document. With `edit-selection` it can also propose a change to that selection. The host discards the change if a newer document revision exists. An empty selection is an insertion point.

### Editor API 1

Export a linear 32-bit memory named `memory` and two functions:

- `creso_input(length: i32) -> i32` reserves space for the UTF-8 request and returns its byte offset. CresoEdit writes the request into that range.
- `creso_run(pointer: i32, length: i32) -> i64` handles the request. The return value packs the response offset in the upper 32 bits and the response length in the lower 32 bits.

The request is a JSON object such as `{"command":"insert","language":"text","selection":"world"}`. Without permission, `language` and `selection` are `null`. Possible responses are `{"type":"none"}`, `{"type":"message","text":"Done"}`, and `{"type":"replace_selection","text":"Hello"}`. Each command runs in a fresh Wasm instance. The host caps execution at 5 million Wasm fuel units and 16 MiB of linear memory. The module must not declare imports.

The [Rust example](../crates/creso-extensions/examples/write-editor-addon.rs) builds an installable package. Run the command in the repository, install the ZIP under **Extensions**, and start **Greeting: Insert Greeting** from Quick Open.

```sh
cargo run --locked -p creso-extensions --example write-editor-addon -- target/example.greeting.zip
```

Package your own module with Python 3.11 or newer, for example `python3 scripts/package-addon.py extension.toml dist/addon --wasm plugin.wasm`.

## Publish to the online catalog

The public [cresoedit-addons](https://github.com/cresohq/cresoedit-addons) repository hosts the ZIPs and the signed catalog. Each changed extension gets its own package version and GitHub Release, for example `addon-creso.language-python-v1.0.1`. The catalog `catalog-v2.json` lives on the `addon-catalog` branch.

### Catalog schema (`catalog-v2.json`)

The file is an Ed25519-signed envelope:

```json
{ "payload": "<json-string>", "signature": "<64-byte-hex>" }
```

`payload` (after JSON parse) uses schema version **1**:

```json
{
  "schema": 1,
  "serial": 42,
  "releases": [
    {
      "manifest": { "id": "creso.language-python", "version": "1.0.1", "api_version": 1, "...": "…" },
      "sha256": "<32-byte-hex of the ZIP>"
    }
  ]
}
```

CresoEdit verifies the signature with the embedded public key and each ZIP against its checksum. Older catalog URLs (`catalog.json`) are no longer read.

`scripts/sign-addon-catalog.py` raises `serial` by one every time it signs. CresoEdit remembers the highest serial it accepted (`catalog-serial` in the add-on folder) and refuses a catalog with a lower one, so an old, validly signed copy served by a stale mirror or an intercepting proxy cannot hide updates. A catalog without `serial` counts as `0`. Always sign on top of the published catalog (`--previous`, which `scripts/publish-extensions.py` passes): a catalog started from scratch would restart at `1` and be refused by every client that saw a later one. An entry that CresoEdit cannot read or that fails validation is skipped on its own; the rest of the catalog stays available.

In the download repository, start a build under **Actions → Publish Extension**. Provide the extension (`color-picker`, `joplin`, or e.g. `python`), the language package version, and the verified CresoEdit source revision. The workflow builds and publishes the package.

Image tools appear under the optional signed `image_tools` field so older CresoEdit clients can continue reading `releases`.

### Platform packages

A native extension (Color Picker, Image Editor, PDF Viewer, Joplin) ships one package per platform for the same version: `macos-aarch64`, `linux-x86_64`, and `linux-aarch64` (later `windows-x86_64` the same way). The workflow builds them on `macos-15`, `ubuntu-latest`, and `ubuntu-24.04-arm` and publishes them together. One catalog entry describes the whole version:

```json
{
  "manifest": { "id": "creso.pdf-viewer", "version": "1.0.0", "platform": "macos-aarch64", "...": "…" },
  "sha256": "<checksum of creso.pdf-viewer-1.0.0.zip>",
  "packages": {
    "linux-x86_64": { "sha256": "<checksum of creso.pdf-viewer-1.0.0-linux-x86_64.zip>" },
    "linux-aarch64": { "sha256": "<checksum of creso.pdf-viewer-1.0.0-linux-aarch64.zip>" }
  }
}
```

- `manifest`, `sha256`, and the release asset `<id>-<version>.zip` are the entry's own package. Older CresoEdit versions read only these and ignore `packages`, so the schema stays `1`. For a new version, the macOS package becomes the entry's own package when it is part of the run.
- Each further platform is a key of `packages` (a platform in the spelling of `std::env::consts`, `<os>-<arch>`) with the checksum of the asset `<id>-<version>-<platform>.zip`. Its `extension.toml` must equal `manifest` except for `platform`.
- CresoEdit installs the package for its own platform. A version without one is listed as "Not available on this platform." instead of offering Install.
- Linux packages can join a version that was published for macOS only: run the workflow with `platforms` set to `linux`, and `scripts/sign-addon-catalog.py` adds them to `packages` of the existing entry. A rebuilt macOS package of a published version is refused, because its checksum differs from the published one.
- `scripts/package-addon.py` names native packages `<id>-<version>-<platform>.zip`; `scripts/publish-extensions.py` uploads each under its asset name. Every native release also gets CresoEdit's license as `<id>-<version>-LICENSE.txt`, and the PDF Viewer its PDFium notices as `<id>-<version>-NOTICES.txt`. These files stay outside the ZIP, because older versions reject unknown archive entries.

The download repository stores the PEM key in the Actions secret `CRESO_ADDON_PRIVATE_KEY` and its 32-byte public key as hex in `CRESO_ADDON_PUBLIC_KEY`. After a key rotation, ship the new public key in CresoEdit as well.

Community package proposals can be submitted as a pull request with source, manifest, and build instructions. When accepted into the curated catalog, the build is added to the release workflow. The `paged-document` kind behind the PDF Viewer is described in [docs/pdf-extension.md](../docs/pdf-extension.md). Future API versions may add editor decorations, panels, document providers, and project events. Each new interface defines which data the host passes and which actions the add-on may request.
