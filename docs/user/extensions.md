# Extensions

Extensions add languages, editors, views, and tools to CresoEdit. Browse, install, update, and remove them in the **Extensions** sidebar.

## Finding and installing

- Open **Extensions** in the sidebar and search the online catalog. Filter with `type:language` for syntax highlighting or `type:extension` for other add-ons; for example `type:language .py` finds the Python language pack, and `id:` keeps only the entry with exactly that name or ID (`type:language id:c` shows C but not C++ or CSS).
- Before installing, CresoEdit shows what an extension can do: which programs it starts, whether it uses the network, files besides the opened document, or stored secrets, and which commands, views, and editors it adds.
- The catalog is signed. Community extensions join it through a reviewed pull request to `cresohq/cresoedit-addons`; CresoEdit's CI builds and signs them.
- **Install from URL…** installs from a GitHub release (paste the release page or the link of one ZIP). **Install Trusted Native ZIP…** installs a package from your disk, for example one you built. Both ask before installing.
- **··· → Check for Updates** looks for newer versions. Installing, disabling, or removing an extension takes effect in every open window.
- Removing an extension asks first and also deletes its settings.

Native extensions run with your user's permissions. Only install extensions you trust.

## Language packs

Tree-sitter language packs add syntax highlighting to open files as soon as you install them. **Settings → Editor → Manage language extensions** opens the Extensions sidebar filtered to language packs. Grammars load only when a file needs them.

Formatting also needs the file's language pack. When it is missing, Format Document says "Install Rust from Extensions → Languages to format this file" (for a Rust file) with a **Show in Extensions** link that opens the Extensions sidebar at that language; Format on save saves without formatting and notes the same.

## Official extensions

| Extension | What it does |
|---|---|
| **Color Picker** | Ships with CresoEdit: edit color literals in your code (`⌘⇧C` on a color). Limit it to some file types with `color_picker_extensions`. |
| **PDF Viewer** | Opens PDFs in a tab: zoom, search, copy text, highlight, and rotate, delete, or reorder pages. |
| **Creso Tables** | CSV and TSV files in an editable grid with sorting, filters, and search, and Excel workbooks (`.xlsx`, `.xlsm`) with sheets, formatting, and formulas. |
| **Hex Editor** | Binary files with offsets, hex bytes, and text side by side; overwrite or insert bytes, search, and jump to an offset. Huge files open at once. Files that are mostly null bytes, such as zero-filled or sparse images, count as binary and open here instead of as text. |
| **Image Editor** | Crop, rotate, flip, annotate, resize, and compress images. |
| **GitHub Stars** | The star count of the project's GitHub repository in the status bar (through `gh`). |
| **Joplin** | Connects to the Web Clipper service of Joplin Desktop. |

On the experimental Windows build, native extensions need a Windows package (`windows-x86_64`); the catalog marks extensions without one as **Not available on this platform**. Color Picker, PDF Viewer, Hex Editor, Creso Tables, and Image Editor can be built for Windows and installed with **Install Trusted Native ZIP…**. The Windows package (`cresoedit-X.Y.Z-windows-x86_64.zip`) ships Color Picker in its `addons` folder; a development build does not. The PDF Viewer keeps its copy of PDFium as `creso-pdfium-<hash>.dll` in your temporary folder and reuses it on later starts.

## Extension settings

Extensions can declare settings, including secrets such as API tokens. Change them under **Settings → Extensions**, globally or as an override for the open project. Secrets are stored in a file only you can read and are never shown again. Values are saved in `config.toml` under `extension_settings` (see the `settings` topic).

## Language tools and decorations

Extensions can add Go to Definition, Find References, Rename Symbol, completions, formatting, live problems with quick fixes, hover text, and editor decorations (gutter icons, highlights, inline hints), for example as a bridge to a language server.

- Turn language tools off with **Settings → Editor → Extension language tools** (`extension_language_tools`) and decorations with **Extension decorations** (`extension_decorations`).
- Pick the formatter per language under **Settings → Editor → Formatters**.

## Status bar items, views, and editors

Extensions can add commands, status bar items, sidebar trees, and full editor tabs. An extension runs only while one of its items, views, or tabs is in use. Right-click the status bar to hide an extension's item for the current project.

## MCP servers from extensions

Extensions can give agent chats their own tools through MCP servers. Each one is off until you turn it on under **Settings → Extensions**; from then on, new chats of every agent get its tools. Disabling or removing the extension takes its servers out of new chats. A server you add under **Settings → MCP Servers** with the same name replaces the extension's server.

## Building your own

Extensions are written in Rust (native) or as WebAssembly editor commands. The developer guide is `docs/extension-api.md` in the CresoEdit repository, with examples in `extensions/`.
