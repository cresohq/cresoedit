# CresoEdit language extensions

Open **Extensions** and search for a language name, a file extension such as `.py`, or `type:language`. A fresh installation opens code as plain text until the matching extension is installed. Installed grammars activate in open editors and are loaded from local storage on startup.

**Install all languages** is available in the `type:language` view. **Remove** switches open files of that language back to plain text.

## Publish or build a single language extension

Publish a language through [Publish Extension](https://github.com/cresohq/cresoedit-addons/actions) with its package ID and a new version. Use Tree-sitter CLI 0.26.13, WASI SDK 32 and Python 3.12 or later to build it locally.

```sh
python3 scripts/package-language-addons.py /path/to/cargo-registry-sources target/extensions --language python --version 1.0.1
```

Add `--fetch-sources` to download the pinned grammar sources into the input directory. Fish is not built from a crate but from a pinned upstream commit, so it always needs this once. The output contains the ZIP and its release metadata for the shared signed catalog.
