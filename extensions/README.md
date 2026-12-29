# CresoEdit extensions

Start with [Build a Rust extension](../docs/extension-api.md) to add commands, status buttons and a searchable document sidebar in one native ZIP.

## Install extensions

Open **Extensions** in the sidebar to search, install, update, disable, or remove add-ons. Use **Install ZIP…** to try a package you built yourself. Installed packages remain available offline.

The Color Picker is a regular Rust extension with a color [language tool](../docs/extension-api.md#language-tools) and ships with the macOS app as a ZIP. The ZIP contains `extension.toml` and the Rust executable `plugin`. The program reports the color literals of open files and formats picked colors in the literal's notation. CresoEdit shows the color swatches and the native dialog, then applies the change to the matching document revision. **Edit Color Under Cursor** is in the command palette. Language extensions appear in the same list — for example `type:language python` or `.py`. `type:extension` shows the remaining extensions. **Settings → Languages** opens the filtered Extensions view.

Build the standalone package with `./scripts/package-color-picker.sh`, then choose the ZIP from `target/addons` under **Extensions → Install Trusted Native ZIP…**. The Color Picker runs with your user permissions. Packages from the online catalog are verified against the signed catalog before install.

Its [colors](../crates/creso-extension-api/src/language/colors.rs) travel in language tool reports: RGBA values and UTF-8 byte ranges, and `language.format-color` receives the original literal and the new RGBA value. Installed 1.x packages, which used a color protocol of their own, are listed as retired; on macOS the bundled 2.0.0 takes their place.

## Install Image Editor

Install **Image Editor** under **Extensions** (search for `image`). To try a build of your own,
run `./scripts/package-image-editor.sh`, then choose the ZIP from `target/addons` under
**Extensions → Install Trusted Native ZIP…**. PNG and JPEG files keep opening in the built-in
viewer; its toolbar then shows **Edit in Image Editor**, and **Open With → Image Editor** in the
Explorer and tab menus opens the same tab. Scroll and zoom as in any canvas tab.

- **Crop** shows a frame around the whole image: drag its edges or corners inward and press
  Enter or **Apply Crop**. Escape or **Cancel** leaves without cropping.
- **Rotate Left**, **Rotate Right**, **Flip Horizontal** and **Flip Vertical** apply at once.
- **Annotate**: choose an arrow, rectangle, or circle and a color, then drag to add each shape.
- **Resize & Compress…** asks for the size as a percentage and, for JPEG, the quality. At 100 %
  only the encoding changes, and saving fails when the file would not get smaller. PNG files use
  lossless compression. The status bar shows both file sizes after saving.
- ⌘Z and ⇧⌘Z undo and redo every edit. ⌘S saves the file; **Save As…** writes a copy in the
  same format and continues in it. Both keep the image's color profile, and a copy gets normal
  file permissions.

Refreshing or changing other extensions keeps unsaved edits. After an update of Image Editor, a
crash, or turning it off and on, the tab keeps its edits and offers to restore them when
**Settings → Editor → Extension editors → Recover unsaved edits** is on (it applies to tabs opened
after turning it on).

Image Editor 2.0 is a regular extension with a [canvas editor](../docs/extension-api.md#canvas-editors).
Version 1.0 used the retired `image-tool` kind; CresoEdit reports it as replaced by a newer
version, and CresoEdit 3.0 keeps installing 1.0 (see [the catalog lists](#catalog-schema)).

## Install PDF Viewer

Install **PDF Viewer** under **Extensions** (search for `pdf`). To try a build of your own, run
`./scripts/package-pdf-viewer.sh`, then choose the ZIP from `target/addons` under
**Extensions → Install Trusted Native ZIP…**. A `.pdf` file then opens in its own tab. Scroll,
zoom with pinch, ⌘+ and ⌘− (⌘0 returns to the starting view), or **Fit Width** and **Fit Page**
in the tab's status line. **Go to Page** (⌘G) jumps to a page; the arrow keys, Page Up, Page Down,
Home and End scroll. Drag across text to select it (double-click selects a word), ⌘C copies it, ⌘A
selects the whole document, and ⌘F searches (Enter for the next match, Shift+Enter for the
previous one, **Aa** to match case). The page tools rotate, move, or delete the page in view, or
the pages you ⌘-click (Ctrl-click). Select text and choose **Highlight** to mark it in the
current **Color**; click a new highlight and press Delete to remove it again. Every edit can be
undone, also after saving. ⌘S saves the changes into the file and **Save As…** writes a copy.
Without the extension, opening a PDF shows a hint in the status bar that leads here.

PDF Viewer 2.0 is a regular extension with a [canvas editor](../docs/extension-api.md#canvas-editors)
for `.pdf` files: CresoEdit scrolls, zooms and caches tiles, the extension renders them with
PDFium, and selection and search matches are overlays CresoEdit draws. Version 1.0 used a
`paged-document` kind of its own, which CresoEdit no longer runs: an installed 1.0 shows
**Update required**. The package contains PDFium; [its README](pdf-viewer/README.md) explains
where that build comes from and how it is verified.

## Install Hex Editor

Install **Hex Editor** under **Extensions** (search for `hex`). To try a build of your own, run
`./scripts/package-hex-editor.sh`, then choose the ZIP from `target/addons` under
**Extensions → Install Trusted Native ZIP…**. Files that look binary and that no other tab type recognizes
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
(`extensions/hex-editor/src/hex`), so large files open at once. Without it, opening a binary file shows a
hint in the status bar with a link to it; nothing is installed for you. Local manifest-only test
packages that turned on a hex editor built into CresoEdit are reported as retired until you remove
or replace them.

## Install Creso Tables

Install **Creso Tables** under **Extensions** (search for `tables`). To try a build of your own,
run `./scripts/package-tables.sh` and choose the ZIP from `target/addons` under
**Extensions → Install Trusted Native ZIP…** ([manifest](tables/extension.toml)).
Only install code you trust. CresoEdit marks local manifest-only test packages as
retired and keeps them on disk until you remove or replace them.

Local CSV and TSV files (`.csv`, `.tsv`, `.tab`) open in a grid. Use **Edit as Text** and
**Show as Table** or the **Toggle Extension Editor / Text** command to switch views.
Both views use the [same text buffer and undo history](../docs/extension-api.md#text-buffer-editors).
Without the extension these files open as text.

- Press Enter or F2 to edit a cell, type to replace it, or use Delete to clear the selection.
  Arrow keys move the cursor and Shift extends a selection. Copy, cut and paste work on blocks.
- Change the detected delimiter or header in the toolbar. Add or remove rows and columns,
  sort by the active column, filter rows or use Find to search visible cells.
  Values such as `007` and `=A1` stay as written.
- In wide files, switch between groups of 256 columns with the toolbar or Tab.
  Find searches across groups. Use the text editor for edits larger than the 4 MiB
  message limit. Paste or edit as text for multiline values or fields
  longer than 1024 bytes. Switching back to the grid resets the filter and cursor.

Local Excel workbooks (`.xlsx`, `.xlsm`) open in the workbook editor. Select a sheet
in the toolbar. For more than five sheets, click the sheet name and enter a number or name.
Use **Go to** for a cell address, including columns beyond the current 256-column page.
The grid shows saved formula results. The status line and edit field show the formula.

Enter numbers, `TRUE` or `FALSE`, dates (`2026-12-13`), or formulas (`=…`). Start with
`'` to keep text as written. The toolbar sets bold, italic and underline, sorts rows,
inserts a row and filters. Undo and redo follow changes across sheets.

Save preserves untouched parts including macros. Excel recalculates formulas when
it opens the saved workbook. Edits that could break references are refused with a reason.
Protected sheets, Strict Open XML workbooks and legacy `.xls` files are read-only.
If another program changes a workbook on disk, use **Save As** to keep both versions
or save again to replace that version.

## Install GitHub Stars

Install **GitHub Stars** under **Extensions** (search for `stars`). To try a build of your own, run
`./scripts/package-github-stars.sh`, then choose the ZIP from `target/addons` under
**Extensions → Install Trusted Native ZIP…**. In a project with a GitHub remote, the status bar
then shows a star and the repository's current star count; the tooltip has the exact number, and
a click opens the repository on GitHub (after CresoEdit 4.4.0; older versions show the exact
number in the status bar). The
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
disabled. Local test packages that enabled the built-in badge are listed as retired
until you install the standalone extension.

## Install Joplin

Install **Joplin** under **Extensions**, then open the Joplin icon in the sidebar. In Joplin Desktop, enable the Web Clipper service. Copy the authorization token from the Web Clipper settings into the Joplin panel in CresoEdit and click **Connect**. A token you entered for an earlier version keeps working.

Joplin is a regular `extension` with a document sidebar ([manifest](joplin/extension.toml)). To try a build of your own, run `bash scripts/package-joplin-extension.sh` and choose the ZIP from `target/addons` under **Extensions → Install Trusted Native ZIP…**. Only install code you trust. Installed 1.0.0 packages, which used a document-provider format of their own, are listed as retired and stay on disk until you update or remove them.

Pick a notebook or enter a search query and press Enter. Clicking a note opens its text as an editor tab. Saving follows the IDE setting **Instant autosave** (otherwise `⌘S`). Joplin Desktop must be running and handles sync. If the note text changed in Joplin since you opened it, CresoEdit reports a conflict and keeps your local edits in the tab.

Use **New Notebook** and each entry's **⋯** menu to [organize notes and notebooks](../docs/user/extensions.md#organizing-joplin-notes).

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

### Catalog schema

The catalog file `catalog-v2.json` is an Ed25519-signed envelope:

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

Community entries (any ID outside `creso.*`) also record where they were built from, which
older CresoEdit versions ignore:

```json
"source": {
  "repository": "https://github.com/your-name/creso-hello",
  "commit": "<full commit SHA>",
  "author": "Your Name"
}
```

`scripts/sign-addon-catalog.py` refuses a community entry without `source`, a `creso.*` entry with
one, a version that is not higher than the published ones, and a repository other than the one the
ID was first published from (unless `--allow-source-change` is passed). CresoEdit skips entries
with an invalid `source`.

CresoEdit verifies the signature with the embedded public key and each ZIP against its checksum. Older catalog URLs (`catalog.json`) are no longer read.

`scripts/sign-addon-catalog.py` raises `serial` by one every time it signs. CresoEdit remembers the highest serial it accepted (`catalog-serial` in the add-on folder) and refuses a catalog with a lower one, so an old, validly signed copy served by a stale mirror or an intercepting proxy cannot hide updates. A catalog without `serial` counts as `0`. Always sign on top of the published catalog (`--previous`, which `scripts/publish-extensions.py` passes): a catalog started from scratch would restart at `1` and be refused by every client that saw a later one. An entry that CresoEdit cannot read or that fails validation is skipped on its own; the rest of the catalog stays available.

In the download repository, start a build under **Actions → Publish Extension**. Provide the extension (`color-picker`, `image-editor`, `pdf-viewer`, `joplin`, `github-stars`, `hex-editor`, `tables`, or e.g. `python`), the language package version, and the verified CresoEdit source revision. The workflow builds and publishes the package.

Newer extension kinds appear under their own optional signed lists (`image_tools`, `paged_documents`, `extensions`, `themes`) so older CresoEdit clients can continue reading `releases`. Extensions with `credential_help` go to `credential_extensions`, extensions with a canvas editor (`surface = "canvas"`, such as Image Editor 2.0) to `canvas_extensions`, and other extensions with `[[language_tools]]` (such as Color Picker 2.0) to `language_tool_extensions`: CresoEdit 3.0 cannot ask for the credential, draw the canvas, or run language tools, so it keeps offering the older version. An extension in one of these lists is refused anywhere else, and the other way round; when more than one applies, the first in that order wins.

### Platform packages

A native extension (Color Picker, Image Editor, PDF Viewer, Joplin, GitHub Stars, Hex Editor, Creso Tables) ships one package per platform for the same version: `macos-aarch64`, `linux-x86_64`, `linux-aarch64`, and `windows-x86_64`. The workflow builds them on `macos-15`, `ubuntu-24.04`, `ubuntu-24.04-arm`, and `windows-2025` and publishes them together. Windows packages link the C runtime statically (`scripts/windows-static-crt.sh`), and the workflow checks that they load only DLLs that ship with Windows. One catalog entry describes the whole version:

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
- Linux or Windows packages can join a version that is already published without them: run the workflow with `platforms` set to `linux` or `windows`, and `scripts/sign-addon-catalog.py` adds them to `packages` of the existing entry. A rebuilt macOS package of a published version is refused, because its checksum differs from the published one.
- `scripts/package-addon.py` names native packages `<id>-<version>-<platform>.zip`; `scripts/publish-extensions.py` uploads each under its asset name. Every native release also gets CresoEdit's license as `<id>-<version>-LICENSE.txt`, and the PDF Viewer its PDFium notices as `<id>-<version>-NOTICES.txt`. These files stay outside the ZIP, because older versions reject unknown archive entries.

The download repository stores the PEM key in the Actions secret `CRESO_ADDON_PRIVATE_KEY` and its 32-byte public key as hex in `CRESO_ADDON_PUBLIC_KEY`. After a key rotation, ship the new public key in CresoEdit as well.

### Community extensions

Community extensions are published through reviewed pull requests on the download repository: a `submissions/<id>.toml` file pins a commit of the author's public repository, a read-only check validates and builds it, and after the maintainer merges it the release workflow builds that commit for every platform and signs it into the catalog. CresoEdit marks these extensions **Community** and links their source. See [Publish your extension](../docs/extension-api.md#publish-your-extension). The files for the download repository (submission format, pull request template, and the workflows that call `extension-submission-check.yml` and `extension-release.yml`) live in [`download-repo/`](download-repo/README.md).

Future API versions may add editor decorations, panels, document providers, and project events. Each new interface defines which data the host passes and which actions the add-on may request.
