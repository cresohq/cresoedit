# Develop local providers and WebAssembly extensions, and publish to the catalog

For native extensions, the usual kind, start with [Build a Rust extension](extension-api.md). CresoEdit's own extensions are complete examples with their history: [cresohq/cresoedit-extensions](https://github.com/cresohq/cresoedit-extensions).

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

The [Joplin extension](https://github.com/cresohq/cresoedit-extensions/blob/main/extensions/joplin) is a working Rust reference for the [protocol](../crates/creso-extension-api/src/protocol.rs).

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

The [Rust example](../crates/creso-extensions/examples/write-editor-addon.rs) builds an installable package. Run the command in the repository, install the ZIP under **Settings → Extensions**, and start **Greeting: Insert Greeting** from Quick Open.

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

Extensions are published by merging a pull request in the download repository: ours and [those of the community](#community-extensions) go the same way. Language packs are built from this repository under **Actions → Publish Extension**, with the language ID (such as `python`), the package version, and the verified CresoEdit source revision.

Newer extension kinds appear under their own optional signed lists (`image_tools`, `paged_documents`, `extensions`, `themes`) so older CresoEdit clients can continue reading `releases`. Extensions with `credential_help` go to `credential_extensions`, extensions with a canvas editor (`surface = "canvas"`, such as Image Editor 2.0) to `canvas_extensions`, and other extensions with `[[language_tools]]` (such as Color Picker 2.0) to `language_tool_extensions`: CresoEdit 3.0 cannot ask for the credential, draw the canvas, or run language tools, so it keeps offering the older version. An extension in one of these lists is refused anywhere else, and the other way round; when more than one applies, the first in that order wins.

### Platform packages

A native extension ships one package per platform for the same version: `macos-aarch64`, `linux-x86_64`, `linux-aarch64`, and `windows-x86_64`. The workflow builds them on `macos-15` (ours on the maintainer's Mac), `ubuntu-24.04`, `ubuntu-24.04-arm`, and `windows-2025` and publishes them together. Windows packages link the C runtime statically (`scripts/windows-static-crt.sh`), and the workflow checks that they load only DLLs that ship with Windows. One catalog entry describes the whole version:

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
- Linux or Windows packages can join a version of a community extension that is already published without them: run **Publish Extension** with `platforms` set to `linux` or `windows`, and `scripts/sign-addon-catalog.py` adds them to `packages` of the existing entry. A rebuilt macOS package of a published version is refused, because its checksum differs from the published one.
- `scripts/package-addon.py` names native packages `<id>-<version>-<platform>.zip`; `scripts/publish-extensions.py` uploads each under its asset name. Every native release also gets the license of the extension as `<id>-<version>-LICENSE.txt`, and the PDF Viewer its PDFium notices as `<id>-<version>-NOTICES.txt`. These files stay outside the ZIP, because older versions reject unknown archive entries.

The download repository stores the PEM key in the Actions secret `CRESO_ADDON_PRIVATE_KEY` and its 32-byte public key as hex in `CRESO_ADDON_PUBLIC_KEY`. After a key rotation, ship the new public key in CresoEdit as well.

### Community extensions

Community extensions are published through reviewed pull requests on the download repository: a `submissions/<id>.toml` file pins a commit of the author's public repository, a read-only check validates and builds it, and after the maintainer merges it the release workflow builds that commit for every platform and signs it into the catalog. CresoEdit marks these extensions **Community** and links their source. See [Publish your extension](extension-api.md#publish-your-extension). The files for the download repository (submission format, pull request template, and the workflows that call `extension-submission-check.yml` and `extension-release.yml`) live in [`download-repo/`](download-repo/README.md).

Future API versions may add editor decorations, panels, document providers, and project events. Each new interface defines which data the host passes and which actions the add-on may request.
