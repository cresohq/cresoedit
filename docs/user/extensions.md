# Extensions

Extensions add languages, editors, views, and tools to CresoEdit. Browse, install, update, and remove them in the **Extensions** sidebar.

## Finding and installing

- Open **Extensions** in the sidebar and search the online catalog. Filter with `type:language` for syntax highlighting or `type:extension` for other add-ons; for example `type:language .py` finds the Python language pack, and `id:` keeps only the entry with exactly that name or ID (`type:language id:c` shows C but not C++ or CSS).
- Before installing, CresoEdit shows what an extension can do: which programs it starts, whether it uses the network, files besides the opened document, or stored secrets, and which commands, views, and editors it adds.
- The catalog is signed. Community extensions join it through a reviewed pull request to `cresohq/cresoedit-addons`; CresoEdit's CI builds and signs them.
- **Install from URL…** installs from a GitHub release (paste the release page or the link of one ZIP). **Install Trusted Native ZIP…** installs a package from your disk, for example one you built. Both ask before installing.
- **··· → Check for Updates** looks for newer versions of an extension installed from a GitHub release. Installing, disabling, or removing an extension takes effect in every open window.
- Removing an extension asks first and also deletes its settings.

Native extensions run with your user's permissions. Only install extensions you trust.

## Updating

- On each start, CresoEdit checks the online catalog once for newer versions of your installed extensions and language packs. When there are any, a toast in the bottom-right corner (in one window) says "1 extension update available" or "N extension updates available" and names them. **Update all** installs them, **Show** opens the Extensions sidebar, and **Later** (or ×) hides the toast until a different set of updates is available. Turn the check off with **Settings → Extensions → Check extensions for updates automatically** (`auto_check_extension_updates`).
- Once the catalog loads, the **Extensions** icon shows the number of available updates across extensions and language packs. The same count appears in **Update all (N)** next to the sidebar title, even when automatic checks are off. Each row with an update shows both versions (for example, **1.0.0 → 1.0.1**) and an **Update** button. Updating a language pack refreshes open files in every window.
- **Update all** first lists every update in one trust dialog, then installs them one after another; progress and errors show in the Extensions sidebar. When the list is longer than the dialog, scroll it: the title and the **Cancel** and **Update all** buttons stay in place.
- Extensions that no longer run on this CresoEdit version get their own "needs an update" dialog at start instead of the toast. While **Update all** installs updates, the dialog waits until every update is done and opens only for extensions that still do not run. Extensions from a GitHub release or a development folder are not part of **Update all**.

## Language packs

New languages appear when **Extensions** refreshes its catalog, even if they were published after your editor version. Search for the language name or file extension with `type:language`. If automatic update checks are off, open **Extensions** to load the catalog.

Installing a pack applies it to matching open files and keeps it available offline. Packs can supply line comments, bracket coloring rules and definitions for the Outline and Go to Definition. A manual language choice takes precedence. Built-in file associations keep priority over additional packs.

Open a `.blood` file and install **Blood** for syntax highlighting. Version 1.0.1 adds support for tagged strings and supplies the red drop icon. Line comments (`//`) and Go to Definition for functions and types work without the pack or a language server.

Language packs can provide file icons for the Explorer and tabs. A specific match in your selected icon pack takes priority. **Minimal** always uses its own icons. Removing a language pack also removes its icon.

Tree-sitter language packs add syntax highlighting to open files as soon as you install them. **Settings → Editor → Manage language extensions** opens the Extensions sidebar filtered to language packs. Grammars load only when a file needs them.

When you open a file whose language pack is missing, a toast in the bottom-right corner offers it. **Install** downloads the pack and colors the file right away, **×** hides the toast for that language until the next start, and **Don't ask again** turns it off for that language. Turn the offer off for every language with **Settings → Editor → Suggest missing language packs** (`suggest_language_packs`).

The Shell language pack also covers Zsh files such as `.zshrc`. It uses the Bash grammar, so syntax that only exists in Zsh can be colored incompletely. Fish files such as `config.fish` have their own Fish language pack. Format Document works on `sh` and Bash files only.

Formatting also needs the file's language pack. When it is missing, Format Document says "Install Rust from Extensions → Languages to format this file" (for a Rust file) with a **Show in Extensions** link that opens the Extensions sidebar at that language; Format on save saves without formatting and notes the same.

## Official extensions

| Extension | What it does |
|---|---|
| **Color Picker** | Ships with CresoEdit: edit color literals in your code (`⌘⇧C` on a color). Limit it to some file types with `color_picker_extensions`. |
| **PDF Viewer** | Opens PDFs in a tab: zoom, search, copy text, highlight, and rotate, delete, or reorder pages. |
| **Creso Tables** | CSV and TSV files in an editable grid with sorting, filters, and search, and Excel workbooks (`.xlsx`, `.xlsm`) with sheets, formatting, and formulas. |
| **Hex Editor** | Binary files with offsets, hex bytes, and text side by side; overwrite or insert bytes, search, and jump to an offset. Huge files open at once. Files that are mostly null bytes, such as zero-filled or sparse images, count as binary and open here instead of as text. |
| **Image Editor** | Crop, rotate, flip, annotate, resize, and compress images. |
| **GitHub Stars** | The star count of the project's GitHub repository in the status bar (through `gh`). Click it to open the repository in your browser. |
| **Joplin** | Connects to the Web Clipper service of Joplin Desktop. A note that is open in several windows follows the window that saves it. A window with unsaved edits keeps them, and saving them reports a conflict instead of overwriting the other version. |

On Windows, native extensions need a Windows package (`windows-x86_64`); the catalog marks extensions without one as **Not available on this platform**. The extensions from CresoEdit itself have one. A community extension may be published without one. The Windows package (`cresoedit-X.Y.Z-windows-x86_64.zip`) ships Color Picker in its `addons` folder; a development build does not. The PDF Viewer keeps its copy of PDFium as `creso-pdfium-<hash>.dll` in your temporary folder and reuses it on later starts.

### Organizing Joplin notes

With the Joplin extension 2.1.0 or later, connect to Joplin Desktop using the token from its Web Clipper settings. Leave Joplin Desktop running.

- Clear any search and click **New Notebook** at the top of the sidebar to create a top-level notebook.
- Open **⋯** beside a notebook and choose **New Note** or **New Sub-notebook**. Enter a title and press Enter. A new note opens for editing.
- Choose **Rename** from the **⋯** menu beside a note or notebook. Renaming a note keeps its open tabs and edits.
- Choose **Move Note…** beside a note, then **⋯ → Move Note Here** beside the destination notebook. **Cancel** leaves the note where it was.
- Choose **Move to Trash** and confirm. Save any pending changes first. Only empty notebooks can be trashed here. Restore items in Joplin Desktop.

## Extension settings

Extensions can declare settings, including secrets such as API tokens. Change them under **Settings → Extensions**, globally or as an override for the open project. Secrets are stored in a file only you can read and are never shown again. Values are saved in `config.toml` under `extension_settings` (see the `settings` topic).

## Language tools and decorations

Extensions can add Go to Definition, Find References, Rename Symbol, completions, formatting, live problems with quick fixes, hover text, and editor decorations (gutter icons, highlights, inline hints), for example as a bridge to a language server.

- Turn language tools off with **Settings → Editor → Extension language tools** (`extension_language_tools`) and decorations with **Extension decorations** (`extension_decorations`).
- Pick the formatter per language under **Settings → Editor → Formatters**.

## Status bar items, views, and editors

Extensions can add commands, status bar items, sidebar trees, and full editor tabs. All parts of an extension share one process per window. It runs only while one of its items, views, or tabs is in use, and may stay ready for up to ten minutes after you ran one of its commands. Commands can work with the selection or, if the extension's details say so, with the whole file: their changes are one undo step. Right-click the status bar to hide an extension's item for the current project.

## MCP servers from extensions

Extensions can give agent chats their own tools through MCP servers. Each one is off until you turn it on under **Settings → Extensions**; from then on, new chats of every agent get its tools. Disabling or removing the extension takes its servers out of new chats. A server you add under **Settings → MCP Servers** with the same name replaces the extension's server.

## Building your own

Extensions are written in Rust (native) or as WebAssembly editor commands. The developer guide is `docs/extension-api.md` in the CresoEdit repository, with small examples next to the SDK. The source of the official extensions is in [cresohq/cresoedit-extensions](https://github.com/cresohq/cresoedit-extensions). Native extensions use the `creso-extension-api` SDK crate, which is licensed under MIT or Apache-2.0 (unlike CresoEdit itself, which is GPL), so your extension can use any license. It has its own version, independent of CresoEdit's; the developer guide says which one to use and how to add it.

Agents in CresoEdit chats can read the developer guide through the built-in documentation tools (`search_docs` and `get_doc`), also in your own project without web access: ask one to build an extension and it looks up the manifest, SDK, views, editors, language tools, packaging, and publishing. Its links point to the matching files on GitHub.
