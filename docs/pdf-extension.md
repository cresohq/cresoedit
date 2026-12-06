# PDF extension design

Status: implemented in [#72](https://github.com/cresohq/cresoedit/issues/72) (which replaced the task list in [#15](https://github.com/cresohq/cresoedit/issues/15)). Notes (Text annotations) were dropped from version 1; highlights are the only markup. The extension lives in `extensions/pdf-viewer`, the host runtime in `crates/creso-extensions/src/paged_api.rs`, and the tab in `crates/creso-ui/src/workspace/pdf_view/`.

CresoEdit opens and edits PDFs through a trusted native extension, not through code built into the app. The first version covers basics only:

- **View:** scroll, zoom, jump to a page, search and copy text.
- **Pages:** rotate, delete, reorder; save or "save as".
- **Markup:** highlight text.

Editing the PDF's own text, forms, signatures, password-protected files, and text extraction for agents are out of scope.

## Why a new extension kind

No current kind can show a PDF:

- Document providers (`creso_extension_api::protocol`) return text for the code editor.
- Image tools (`creso_extension_api::image`) work on one PNG/JPEG frame, and each request starts a new process.
- Wasm editor plugins run editor commands with limited fuel and memory, and have no file access.

A PDF needs many renders per session (one per visible page and zoom level), text per page, and a save that rewrites the file. Starting a process and parsing the PDF again for every page would make scrolling slow. The new kind therefore uses **one long-lived process per open PDF**.

## Manifest

```toml
id = "creso.pdf-viewer"
name = "PDF Viewer"
description = "Open, read, and search PDFs; rotate, delete, and reorder pages; highlight text."
version = "1.0.0"
api_version = 1
kind = "paged-document"
platform = "macos-aarch64"
document_formats = ["pdf"]
```

- `kind = "paged-document"` (`AddonKind::PagedDocument`) is native (`is_native() == true`), so it is installed only from the signed catalog or through **Install Trusted Native ZIP…**.
- `document_formats` is required for this kind, may not be empty, and is rejected for every other kind (the same rule as `image_formats`). Version 1 knows only `pdf`. The name is generic so that later paged formats can reuse the protocol.
- At most one installed `paged-document` extension handles a given format. Installing a second one with a different `id` for the same format fails with an error that names the installed one. Updating the installed extension (same `id`) is allowed. If two such packages are found anyway when the extensions are loaded (for example after a manual copy), the first in load order is used and the Extensions view marks the other as inactive.
- The catalog lists these packages under a new optional signed field `paged_documents`, next to `image_tools`. Older clients keep reading `releases` and never see a kind they cannot parse.

### Package size and the engine

The engine is [PDFium](https://pdfium.googlesource.com/pdfium/) (BSD-3-Clause, with Apache-2.0 parts), called through the `pdfium-render` crate (MIT OR Apache-2.0). It runs on macOS, Linux, and Windows. MuPDF (AGPL) and Apple's PDFKit (macOS only) do not fit.

PDFium is **statically linked into the `plugin` executable**. The package format stays the same (`extension.toml` plus one executable, one code signature, extracted to a private temporary file like today). A static PDFium adds about 6–10 MiB, so the package limit becomes per kind: `MAX_PACKAGE` stays 4 MiB for other kinds, and `paged-document` gets 32 MiB. Today the limit is applied before the kind is known, so the check gets two stages: read at most 32 MiB, parse the manifest, then enforce 4 MiB unless the kind is `paged-document`. Catalog downloads take the limit from the signed `manifest.kind` of the release. The download timeout grows with the package size, because the current fixed 30 s timeout is too short for a 32 MiB package on a slow connection. If a platform has no usable static PDFium build, its implementation issue may instead add one shared library to the package format. That needs its own signing and path rules and is not part of version 1.

The licenses require publishing PDFium's notice together with the notices of the third-party code it bundles (FreeType, libjpeg-turbo, libpng, zlib, Little CMS, OpenJPEG, Abseil, and others listed in its `third_party` directory). They are published with the package in `cresoedit-addons`.

## Protocol (`creso_extension_api::paged`, version 1)

### Transport

- CresoEdit starts the executable when a PDF tab is first shown, with a cleared environment and piped stdin/stdout. stderr is drained to its end on a dedicated thread, and the first 4 KiB are kept and logged at `debug`. A full stderr pipe can therefore never block the process.
- Each message is one line of JSON (UTF-8, `\n`-terminated). Every request has a numeric `id`, and the matching response repeats it.
- The host sends **one request at a time** and waits for its response (PDFium is single-threaded anyway). Queued renders that a newer scroll or zoom has made obsolete are dropped before they are sent, so the process never works on pages the user has scrolled past.
- A response line may be at most 16 MiB. Pixels never travel through the pipe: renders go to a temporary file owned by the host.
- Timeouts: `open` 30 s, `render`/`text` 10 s, a `search` chunk 10 s, `save` 120 s. On a timeout, an invalid response, or an exit, the host kills the process, shows the error in the tab, and starts a new process on the next action. The host reopens the same snapshot, so no edits kept on the host are lost.
- `close` asks the process to exit. The host kills it if it is still running 2 s later. The host keeps stdin open for the whole session, and the extension **must exit when stdin reaches end of file**. Then the process ends even if CresoEdit crashes or is killed.

### Coordinates

- Page sizes and text boxes use **PDF points of the page's CropBox in its displayed orientation** (after the page's `/Rotate`), with the origin at the displayed top-left corner of the CropBox and y pointing down. The extension does the conversion to and from PDF user space (CropBox offset, `/Rotate`, y flip) in both directions: for `text` and for writing markup on `save`.
- Rotations the user adds in CresoEdit are a multiple of 90° (`0`, `90`, `180`, `270`, clockwise) and are passed explicitly. The host maps between screen and page coordinates; the extension never sees screen pixels.

### Requests and responses

| Request | Fields | Response |
| --- | --- | --- |
| `open` | `source` (read-only snapshot path) | `opened { pages: [{ width, height }] }` (points, one entry per page) |
| `render` | `page`, `rotation`, `scale` (pixels per point), optional `clip` (`x`, `y`, `width`, `height` in output pixels), `output` (path) | `rendered { width, height }` |
| `text` | `page` | `text { chars: [{ c, rect: [x0, y0, x1, y1] }] }`, one entry per Unicode scalar in the order of the page's text layer, with `rect` in points |
| `search` | `query`, `match_case`, `start_page`, `max_pages` | `matches { hits: [{ page, start, len }], next_page }` (`start`/`len` count entries of that page's `text` chars; `next_page` is `null` at the end) |
| `save` | `output` (path), `pages: [{ source, rotation }]`, `markup` (see below) | `saved` |
| `close` | — | none; the process exits |

`chars` is the extension's own index space, and `search` hits must use it. PDFium counts UTF-16 units and includes generated characters, so the extension maps its indices to `chars` entries (surrogate pairs become one entry; generated spaces and line breaks become entries without a box only where they separate words). Version 1 keeps the text layer's order; it does not reorder text into columns.

Any request can instead get `error { message }`, which the tab shows as a user-facing message (for example, "This PDF is password-protected, which is not supported yet").

**Render output** is raw BGRA8, rows top to bottom, with no padding, the byte order of GPUI's `RenderImage`. The page is painted on white and every pixel is opaque (alpha 255), so the straight vs. premultiplied alpha question cannot come up. The host checks that the file holds exactly `width × height × 4` bytes, that each side is at most 8192 px, and that the whole is at most 64 MiB. PNG encoding and decoding would cost more CPU than reading the raw file. Pages that would be larger at the current zoom are requested as tiles through `clip`.

**Search** runs in chunks of `max_pages` (the host uses 16), so renders can run between chunks and a long document never blocks scrolling.

**Save** writes a new PDF to `output`, a temporary file next to the destination:

- `pages` is the final page order. Each entry names a page of the opened snapshot (`source`, zero-based) and the rotation the user added. Pages not listed are deleted. A page may not be listed twice in version 1.
- `markup` is a list of `highlight { page, quads: [[x0, y0, x1, y1]], color }`, written as a standard PDF Highlight annotation. `page` refers to the source page, and coordinates use that page's orientation before the added rotation. `color` is `#RRGGBB`.
- Existing annotations in the file are kept and rendered, but version 1 cannot edit or remove them.

## Host runtime (`creso-extensions`)

Activating the package keeps only the validated manifest and the path of the installed archive. Unlike `ImageTool`, the executable is **not** extracted when the extensions are loaded: `paged_api::PagedDocumentTool` extracts it to a private temporary file the first time a PDF is opened and reuses it after that. `PagedDocumentTool::open(path)` runs on a background thread:

1. It copies the file into a private temporary directory (snapshot, at most 512 MiB) and records the original's size and modification time as a fingerprint.
2. It starts the process and sends `open`.
3. It returns a `PagedSession`, which owns the process, the snapshot directory, and the request queue.

`creso-extensions` has no GPUI executor, so ending a session is explicit and never blocks the caller. `PagedSession::close(self)` sends `close`, waits up to 2 s, kills the process, and deletes the snapshot; the UI moves it into a background task when the tab closes. If a session is dropped without `close`, `Drop` only closes stdin and kills the process without waiting, and hands reaping and file removal to a detached thread.

The snapshot keeps the view stable when another program changes the file, and lets **Save** replace the original while the process still reads the snapshot.

Writing (Save / Save As):

1. Send `save` with an output path in the destination's directory.
2. For **Save**, compare the original's fingerprint with the one recorded at open. If it changed, keep the edits, report a conflict, and offer **Save As…** (the same rule as Joplin notes).
3. Replace the destination atomically. For **Save**, resolve symlinks first so that the link target is replaced, and copy the original's permissions onto the new file before the rename. **Save As…** to an existing path relies on the save dialog's overwrite confirmation and never replaces a file the user did not confirm (no-clobber otherwise, as in the image exporter). Then reopen the session from the new file. Page indices and the edit list start fresh, and the undo history is cleared.

All protocol types and validation (manifest rules, response checks, size limits, request queue/cancellation) live in pure functions with unit tests. A fake extension program built only for tests covers spawn, timeout, crash, and reopen.

## UI (`creso-ui`)

- `creso_core::FileKind` gets a `Pdf` variant for `.pdf`. The workspace opens a `Pdf` file in a PDF tab when an enabled `paged-document` extension claims `pdf`. Without one, the tab shows a short message with a button that opens **Extensions** filtered to PDF Viewer. Page tools live in a **Pages** panel (thumbnails, closed by default) and the shared preview toolbar; highlights come in four colors. A PDF tab is its own GPUI entity (`workspace/pdf_view/`), not new fields on `CresoWorkspace` (AGENTS.md §3.1).
- **Layout state** (`pdf_view/layout.rs`, testable without GPUI) holds the page sizes, the added rotations, zoom, and gaps. It computes the vertical page strip, the visible page range for a scroll offset, the tiles for each visible page, and screen↔page coordinate mapping.
- **Rendering:** only visible pages plus one page above and below are requested, at `zoom × window scale factor`. Each scroll or zoom bumps a generation number; older queued requests are dropped. During a zoom, the previous bitmap is drawn scaled until the sharp one arrives. Bitmaps live in one LRU cache shared by all PDF tabs and limited to 192 MiB, and off-screen pages are evicted first. Evicting an image also frees its GPU atlas entry (`Window::drop_image`), otherwise the textures would stay allocated.
- **Text:** `text` is requested only for visible pages, and only once the user starts a selection or a search. It is cached per page. Selection, copy, and search highlighting work on those character boxes.
- **Edits** live in a pure edit model (`pdf_view/edits.rs`): the page list `[{ source, rotation }]` and the markup list, with undo/redo. Rendering uses `source` and `rotation` from the model, so deletes and reorders show immediately. A rotated page gets the new frame size at once and shows a blank page until the re-render at the new `rotation` arrives. The tab shows the usual unsaved-changes dot.
- **Performance:** nothing loads until a PDF tab is shown: no process, no engine, no snapshot. The tab has no timers and does no work while idle. A hidden PDF tab keeps its process but drops bitmaps outside its last visible range. A restored session starts the process only when the tab is first shown. A perf-harness scenario scrolls a PDF tab backed by a fake session and guards its render count (AGENTS.md §3.3).

## Implementation order

See the task list in [#15](https://github.com/cresohq/cresoedit/issues/15). In short: protocol and manifest → host runtime → the PDFium extension → the viewer tab → text selection, copy, and search → saving page edits → page panel → markup → publishing in the catalog.
