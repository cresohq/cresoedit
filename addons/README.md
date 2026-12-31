# CresoEdit language extensions

Open **Extensions** and search for a language name, a file extension such as `.py`, or `type:language`. A fresh installation opens code as plain text until the matching extension is installed. Installed grammars activate in open editors and are loaded from local storage on startup.

**Install all languages** is available in the `type:language` view. **Remove** switches open files of that language back to plain text.

## Publish or build a single language extension

Publish a language through [Publish Extension](https://github.com/cresohq/cresoedit-addons/actions) with its package ID and a new version. Use Tree-sitter CLI 0.26.13, WASI SDK 32 and Python 3.12 or later to build it locally.

```sh
python3 scripts/package-language-addons.py /path/to/cargo-registry-sources target/extensions --language python --version 1.0.1
```

Add `--fetch-sources` to download the pinned grammar sources into the input directory. Blood and Fish use pinned upstream commits, so both need this option on the first build. The output contains the ZIP and its release metadata for the shared signed catalog.

Blood uses `editors/tree-sitter/` and `site/public/favicon.svg` from the same commit of `anomalyco/blood`. The fetch step generates the parser with Tree-sitter's native JavaScript runtime. When updating `BLOOD_REVISION`, check the grammar, scanner, highlighting queries and icon together.

## Add a language without rebuilding the editor

For a single Tree-sitter grammar, add a recipe in `addons/languages/<id>.toml`. Its ID must start with a lowercase ASCII letter and contain only lowercase ASCII letters, digits and hyphens, up to 48 characters. Use a new ID and avoid built-in syntax keys and aliases. The existing editor code still handles the built-in languages and multi-grammar packages.

For example, save this as `gleam.toml` to try a local build.

```toml
repository = "https://github.com/gleam-lang/tree-sitter-gleam"
revision = "fa6d0d94804f1b342e175865a3dbeb316ee5115e"

[language]
name = "Gleam"
extensions = ["gleam"]
line_comment = "//"
brackets = "simple"
symbols = true
```

Pin a full commit in a GitHub repository named `tree-sitter-<id>` with the generated parser, a root `LICENSE` and `queries/highlights.scm`. Put any query overrides in `addons/queries/<id>/` and optional SVG file icons in `addons/icons/<id>.svg` (and `addons/icons/<id>-light.svg` for light themes; packed as `icon.svg` / `icon-light.svg` and used unless the active icon pack overrides them). The grammar exports the same language ID. List one to sixteen lower-case extensions without dots. Built-in file types take precedence, then the first installed ID in alphabetical order.

The last three fields are optional. A line comment uses one to eight ASCII punctuation characters. Choose `simple`, `c`, `javascript`, `python` or `rust` for quote and block comment rules. With `symbols = true`, provide a Tree-sitter `tags.scm` that pairs `@name` with `@definition.function`, `@definition.type` or another supported definition in [the tags reader](../crates/creso-ui/src/language_addons/symbols.rs). The editor uses those captures for navigation.

Run the local example from the repository root with the tools above and `TREE_SITTER_WASI_SDK_PATH` set.

```sh
python3 scripts/package-language-addons.py target/grammar-sources target/gleam-test --fetch-sources --recipe /path/to/gleam.toml
cp target/gleam-test/creso.language-gleam-1.0.0.zip target/gleam-test/gleam.zip
CRESO_ADDON_DIR="$PWD/target/gleam-test" cargo test --locked -p creso-ui --lib -- --ignored release_archives_ dynamic_pack_lifecycle --test-threads=1
```

For publication, merge the reviewed recipe into this repository and use **Publish Extension** with the ID and a new version. The packaging script copies the same language description into the signed release entry and the ZIP manifest. CresoEdit reads the catalog to offer the pack and the installed ZIP to restore it offline. Builds predating dynamic language support continue to list only their built-in languages.
