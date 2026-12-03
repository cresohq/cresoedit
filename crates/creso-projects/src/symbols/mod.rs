//! Lightweight, zero-LSP project symbol index and Go-to-Definition resolver.
//!
//! Indexes classes, interfaces, traits, enums, structs, functions, methods, and constants in
//! parallel without spawning any external language server. Includes first-class PHP support
//! (`namespace`, `use ... as ...`, and `composer.json` PSR-4 autoloading) alongside Rust,
//! TypeScript/JavaScript, Python, Go, and other languages.

mod composer;
mod extract;
mod resolve;

use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use creso_core::LanguageId;
use ignore::{WalkBuilder, WalkState};

use crate::skip::is_always_skipped_entry_name;
use crate::tree::relative_display_path;
use composer::ComposerAutoload;

pub use extract::{active_symbols_at_line, extract_file_symbols};
pub use resolve::CursorToken;

/// Skip source files larger than 512 KiB during background symbol indexing.
const MAX_SYMBOL_FILE_BYTES: u64 = 512 * 1024;
/// Maximum number of source files indexed per workspace to keep memory tiny.
const MAX_INDEXED_FILES: usize = 15_000;

/// Kind of symbol extracted from source code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    /// Class declaration (`class Foo`).
    Class,
    /// Interface or protocol (`interface Foo`, `protocol Foo`).
    Interface,
    /// Trait declaration (`trait Foo`).
    Trait,
    /// Enumeration (`enum Foo`).
    Enum,
    /// Struct or record (`struct Foo`).
    Struct,
    /// Type alias (`type Foo = ...`).
    Type,
    /// Free/top-level function.
    Function,
    /// Class/struct/trait method.
    Method,
    /// Constant or static item.
    Const,
    /// Module or namespace.
    Module,
}

impl SymbolKind {
    /// Short human-readable badge label for Quick Open, hover previews, and pickers.
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Class => "class",
            Self::Interface => "interface",
            Self::Trait => "trait",
            Self::Enum => "enum",
            Self::Struct => "struct",
            Self::Type => "type",
            Self::Function => "fn",
            Self::Method => "method",
            Self::Const => "const",
            Self::Module => "mod",
        }
    }
}

/// A single symbol definition discovered inside a source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolDef {
    /// Short symbol name (e.g. `OrderService`, `createOrder`).
    pub name: String,
    /// Optional fully-qualified name (e.g. `App\Services\OrderService` for PHP).
    pub qualified_name: Option<String>,
    /// Symbol kind.
    pub kind: SymbolKind,
    /// Absolute path to the defining file.
    pub path: PathBuf,
    /// Forward-slash relative path from the project root.
    pub relative_path: String,
    /// 1-based line number of the definition.
    pub line: usize,
    /// 1-based UTF-8 character column of the symbol identifier.
    pub column: usize,
    /// Trimmed single-line signature preview.
    pub signature: String,
    /// Language of the defining file.
    pub language: LanguageId,
    /// Enclosing class/struct/trait name, when this symbol is a member.
    pub container: Option<String>,
}

/// Ranked Go-to-Definition destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinitionTarget {
    /// Absolute target file path.
    pub path: PathBuf,
    /// Forward-slash relative path for display in hover tips and pickers.
    pub relative_path: String,
    /// 1-based target line number.
    pub line: usize,
    /// 1-based target column number.
    pub column: usize,
    /// Target symbol name.
    pub name: String,
    /// Single-line signature preview.
    pub signature: String,
    /// Target symbol kind.
    pub kind: SymbolKind,
    /// Internal ranking score (higher = stronger match).
    pub score: i32,
}

/// Compact reference to a single [`SymbolDef`] stored inside [`SymbolIndex::files`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SymbolRef {
    file_id: u32,
    symbol_idx: u32,
}

/// In-memory project symbol index built asynchronously on a background thread.
///
/// Each [`SymbolDef`] is stored once per indexed file; the name lookup table holds compact 8-byte
/// `(file_id, symbol_idx)` references instead of duplicating symbol records and heap strings.
#[derive(Debug, Default, Clone)]
pub struct SymbolIndex {
    pub(crate) root: PathBuf,
    files: Vec<Option<Vec<SymbolDef>>>,
    file_ids: HashMap<PathBuf, u32>,
    free_file_ids: Vec<u32>,
    by_name: HashMap<String, Vec<SymbolRef>>,
    /// PHP Composer PSR-4 and classmap autoloading (`composer.json` + `vendor/composer/autoload_*.php`).
    pub(crate) composer: ComposerAutoload,
}

impl SymbolIndex {
    /// Builds a fresh symbol index for `root` by walking non-ignored source files in parallel.
    pub fn build_for_project(root: &Path) -> Self {
        let composer = ComposerAutoload::load(root);
        let collected: Mutex<Vec<(PathBuf, Vec<SymbolDef>)>> = Mutex::new(Vec::new());
        let file_count = std::sync::atomic::AtomicUsize::new(0);

        let mut builder = WalkBuilder::new(root);
        builder
            .hidden(false)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .filter_entry(|entry| {
                if entry.depth() == 0 {
                    return true;
                }
                !is_always_skipped_entry_name(entry.file_name())
            });

        builder.build_parallel().run(|| {
            let root = root.to_path_buf();
            let collected = &collected;
            let file_count = &file_count;
            Box::new(move |entry| {
                let Ok(entry) = entry else {
                    return WalkState::Continue;
                };
                if !entry.file_type().is_some_and(|ft| ft.is_file()) {
                    return WalkState::Continue;
                }
                let path = entry.into_path();
                let language = LanguageId::from_path(&path);
                if !is_symbol_indexable_language(language) {
                    return WalkState::Continue;
                }
                if file_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                    >= MAX_INDEXED_FILES
                {
                    return WalkState::Quit;
                }
                let Ok(meta) = fs::metadata(&path) else {
                    return WalkState::Continue;
                };
                if meta.len() > MAX_SYMBOL_FILE_BYTES {
                    return WalkState::Continue;
                }
                let Ok(source) = fs::read_to_string(&path) else {
                    return WalkState::Continue;
                };
                let rel = relative_display_path(&path, &root);
                let symbols = extract_file_symbols(&path, &rel, language, &source);
                if !symbols.is_empty()
                    && let Ok(mut guard) = collected.lock()
                {
                    guard.push((path, symbols));
                }
                WalkState::Continue
            })
        });

        let mut index = Self {
            root: root.to_path_buf(),
            files: Vec::new(),
            file_ids: HashMap::new(),
            free_file_ids: Vec::new(),
            by_name: HashMap::new(),
            composer,
        };

        if let Ok(entries) = collected.into_inner() {
            index.files.reserve(entries.len());
            index.file_ids.reserve(entries.len());
            for (path, symbols) in entries {
                index.insert_file_symbols(path, symbols);
            }
        }
        index
    }

    /// Project root directory this index was built for.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Re-indexes a batch of changed paths incrementally from disk (removing deleted ones).
    pub fn update_files(&mut self, paths: &[PathBuf]) {
        for path in paths {
            self.update_file(path);
        }
    }

    /// Re-indexes a single file from disk (or removes it if deleted/unreadable).
    pub fn update_file(&mut self, path: &Path) {
        self.remove_file(path);
        if path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
            n == "composer.json" || n == "autoload_psr4.php" || n == "autoload_classmap.php"
        }) {
            self.composer = ComposerAutoload::load(&self.root);
            return;
        }
        let language = LanguageId::from_path(path);
        if !is_symbol_indexable_language(language) {
            return;
        }
        let Ok(meta) = fs::metadata(path) else {
            return;
        };
        if !meta.is_file() || meta.len() > MAX_SYMBOL_FILE_BYTES {
            return;
        }
        let Ok(source) = fs::read_to_string(path) else {
            return;
        };
        let rel = relative_display_path(path, &self.root);
        let symbols = extract_file_symbols(path, &rel, language, &source);
        if !symbols.is_empty() {
            self.insert_file_symbols(path.to_path_buf(), symbols);
        }
    }

    /// Removes all indexed symbols belonging to `path`.
    pub fn remove_file(&mut self, path: &Path) {
        let Some(file_id) = self.file_ids.remove(path) else {
            return;
        };
        let Some(slot) = self.files.get_mut(file_id as usize) else {
            return;
        };
        let Some(old) = slot.take() else {
            return;
        };
        self.free_file_ids.push(file_id);
        for sym in old {
            if let Some(bucket) = self.by_name.get_mut(&sym.name) {
                bucket.retain(|entry| entry.file_id != file_id);
                if bucket.is_empty() {
                    self.by_name.remove(&sym.name);
                }
            }
        }
    }

    /// Returns the total number of indexed symbol definitions across the project.
    pub fn total_symbols(&self) -> usize {
        self.files.iter().flatten().map(Vec::len).sum()
    }

    /// Iterates over all indexed symbol definitions matching exact short `name`.
    pub(crate) fn symbols_by_name(&self, name: &str) -> impl Iterator<Item = &SymbolDef> {
        self.by_name
            .get(name)
            .into_iter()
            .flat_map(|refs| refs.iter())
            .filter_map(|sym_ref| {
                self.files
                    .get(sym_ref.file_id as usize)
                    .and_then(Option::as_ref)
                    .and_then(|symbols| symbols.get(sym_ref.symbol_idx as usize))
            })
    }

    /// Searches project symbols matching `query` (case-insensitive substring/prefix ranking).
    pub fn search_symbols(&self, query: &str, limit: usize) -> Vec<&SymbolDef> {
        let needle = query.trim().to_ascii_lowercase();
        let mut scored: Vec<(i32, &SymbolDef)> = Vec::new();
        for symbols in self.files.iter().flatten() {
            for sym in symbols {
                let lower_name = sym.name.to_ascii_lowercase();
                let score = if needle.is_empty() {
                    match sym.kind {
                        SymbolKind::Class
                        | SymbolKind::Interface
                        | SymbolKind::Trait
                        | SymbolKind::Struct
                        | SymbolKind::Enum => 100,
                        _ => 50,
                    }
                } else if lower_name == needle {
                    500
                } else if lower_name.starts_with(&needle) {
                    350
                } else if lower_name.contains(&needle) {
                    200
                } else if sym
                    .qualified_name
                    .as_deref()
                    .is_some_and(|q| q.to_ascii_lowercase().contains(&needle))
                {
                    120
                } else {
                    continue;
                };
                scored.push((score, sym));
            }
        }
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.name.len().cmp(&b.1.name.len()))
                .then_with(|| a.1.relative_path.cmp(&b.1.relative_path))
                .then_with(|| a.1.line.cmp(&b.1.line))
        });
        scored.into_iter().take(limit).map(|(_, sym)| sym).collect()
    }

    /// Resolves Go-to-Definition targets for the symbol or import at `byte_offset`.
    ///
    /// Returns the clickable UTF-8 byte range inside `source` along with ranked targets.
    pub fn resolve_definition(
        &self,
        current_file: Option<&Path>,
        source: &str,
        byte_offset: usize,
        language: LanguageId,
    ) -> Option<(Range<usize>, Vec<DefinitionTarget>)> {
        resolve::resolve_definition(self, current_file, source, byte_offset, language)
    }

    /// Resolves a PHP fully-qualified class/interface/trait/enum name via Composer autoloading.
    pub(crate) fn resolve_psr4_class_path(&self, fqn: &str) -> Option<PathBuf> {
        self.composer.resolve_class_path(fqn)
    }

    fn insert_file_symbols(&mut self, path: PathBuf, symbols: Vec<SymbolDef>) {
        if self.file_ids.contains_key(&path) {
            self.remove_file(&path);
        }
        let file_id = if let Some(reused) = self.free_file_ids.pop() {
            reused
        } else {
            let Ok(next) = u32::try_from(self.files.len()) else {
                return;
            };
            self.files.push(None);
            next
        };
        for (idx, sym) in symbols.iter().enumerate() {
            let Ok(symbol_idx) = u32::try_from(idx) else {
                break;
            };
            self.by_name
                .entry(sym.name.clone())
                .or_default()
                .push(SymbolRef {
                    file_id,
                    symbol_idx,
                });
        }
        self.file_ids.insert(path, file_id);
        if let Some(slot) = self.files.get_mut(file_id as usize) {
            *slot = Some(symbols);
        }
    }
}

/// Returns `true` when `language` supports lightweight symbol extraction and Go-to-Definition.
#[must_use]
pub const fn is_symbol_indexable_language(language: LanguageId) -> bool {
    matches!(
        language,
        LanguageId::Php
            | LanguageId::Rust
            | LanguageId::TypeScript
            | LanguageId::Tsx
            | LanguageId::JavaScript
            | LanguageId::Jsx
            | LanguageId::Python
            | LanguageId::Go
            | LanguageId::Java
            | LanguageId::Kotlin
            | LanguageId::CSharp
            | LanguageId::Swift
            | LanguageId::C
            | LanguageId::Cpp
            | LanguageId::Ruby
            | LanguageId::Lua
            | LanguageId::Zig
            | LanguageId::Shell
    )
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use creso_core::LanguageId;
    use tempfile::tempdir;

    use super::{SymbolIndex, SymbolKind, active_symbols_at_line, extract_file_symbols};

    #[test]
    fn php_use_alias_and_psr4_and_this_method_resolve_accurately() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        fs::create_dir_all(dir.path().join("src/Services"))?;
        fs::create_dir_all(dir.path().join("src/Controllers"))?;
        fs::write(
            dir.path().join("composer.json"),
            r#"{"autoload":{"psr-4":{"App\\":"src/"}}}"#,
        )?;

        let service_path = dir.path().join("src/Services/OrderService.php");
        fs::write(
            &service_path,
            "<?php\nnamespace App\\Services;\n\nclass OrderService\n{\n    public function createOrder(): void {}\n}\n",
        )?;

        let ctrl_path = dir.path().join("src/Controllers/OrderController.php");
        let ctrl_src = "<?php\nnamespace App\\Controllers;\n\nuse App\\Services\\OrderService as Orders;\n\nclass OrderController\n{\n    public function store(Orders $svc): void\n    {\n        $this->validate();\n        $svc->createOrder();\n    }\n\n    private function validate(): void {}\n}\n";
        fs::write(&ctrl_path, ctrl_src)?;

        let index = SymbolIndex::build_for_project(dir.path());
        assert!(index.total_symbols() >= 4);

        // 1. Clicking alias `Orders` resolves to `App\Services\OrderService`.
        let alias_offset = ctrl_src
            .find("Orders $svc")
            .ok_or("missing Orders offset")?;
        let (_, hits) = index
            .resolve_definition(
                Some(&ctrl_path),
                ctrl_src,
                alias_offset + 2,
                LanguageId::Php,
            )
            .ok_or("expected alias resolution")?;
        let first = hits.first().ok_or("missing first hit")?;
        assert_eq!(first.path, service_path);
        assert_eq!(first.relative_path, "src/Services/OrderService.php");
        assert_eq!(first.line, 4);
        assert_eq!(first.kind, SymbolKind::Class);

        // 2. Clicking `$this->validate()` resolves to `validate` in OrderController.
        let this_offset = ctrl_src
            .find("validate()")
            .ok_or("missing validate offset")?;
        let (_, method_hits) = index
            .resolve_definition(Some(&ctrl_path), ctrl_src, this_offset + 2, LanguageId::Php)
            .ok_or("expected method resolution")?;
        let method_first = method_hits.first().ok_or("missing method hit")?;
        assert_eq!(method_first.path, ctrl_path);
        assert_eq!(method_first.line, 14);
        assert_eq!(method_first.kind, SymbolKind::Method);

        // 3. Clicking `use App\Services\OrderService` opens OrderService.php.
        let use_offset = ctrl_src
            .find("App\\Services\\OrderService")
            .ok_or("missing use offset")?;
        let (_, use_hits) = index
            .resolve_definition(Some(&ctrl_path), ctrl_src, use_offset + 6, LanguageId::Php)
            .ok_or("expected use resolution")?;
        assert_eq!(use_hits.first().map(|h| &h.path), Some(&service_path));

        // 4. Breadcrumbs inside `store` return `[OrderController, store]`.
        let ctrl_syms = extract_file_symbols(
            &ctrl_path,
            "src/Controllers/OrderController.php",
            LanguageId::Php,
            ctrl_src,
        );
        let chain = active_symbols_at_line(&ctrl_syms, 10);
        let names: Vec<&str> = chain.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["OrderController", "store"]);
        Ok(())
    }

    #[test]
    fn rust_mod_and_ts_relative_import_resolve_files() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let rs_lib = dir.path().join("lib.rs");
        let rs_helper = dir.path().join("helper.rs");
        fs::write(&rs_helper, "pub struct Helper;\n")?;
        let lib_src = "mod helper;\nuse helper::Helper;\n";
        fs::write(&rs_lib, lib_src)?;

        let ts_app = dir.path().join("app.ts");
        let ts_btn = dir.path().join("Button.tsx");
        fs::write(&ts_btn, "export function Button() { return null; }\n")?;
        let app_src = "import { Button } from './Button';\n";
        fs::write(&ts_app, app_src)?;

        let index = SymbolIndex::build_for_project(dir.path());

        let mod_off = lib_src.find("helper;").ok_or("missing mod helper")?;
        let (_, mod_hits) = index
            .resolve_definition(Some(&rs_lib), lib_src, mod_off + 2, LanguageId::Rust)
            .ok_or("expected mod helper target")?;
        assert_eq!(mod_hits.first().map(|h| &h.path), Some(&rs_helper));

        let imp_off = app_src.find("./Button").ok_or("missing ./Button")?;
        let (_, imp_hits) = index
            .resolve_definition(Some(&ts_app), app_src, imp_off + 3, LanguageId::TypeScript)
            .ok_or("expected ./Button target")?;
        assert_eq!(imp_hits.first().map(|h| &h.path), Some(&ts_btn));
        Ok(())
    }

    #[test]
    fn php_vendor_interface_and_typed_parameter_method_resolve_via_composer()
    -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let psr_file = dir
            .path()
            .join("vendor/psr/http-message/src/ServerRequestInterface.php");
        let composer_dir = dir.path().join("vendor/composer");
        fs::create_dir_all(psr_file.parent().ok_or("missing psr parent")?)?;
        fs::create_dir_all(&composer_dir)?;
        fs::write(dir.path().join(".gitignore"), "vendor/\n")?;
        fs::write(
            &psr_file,
            "<?php\nnamespace Psr\\Http\\Message;\n\ninterface ServerRequestInterface\n{\n    public function getQueryParams();\n}\n",
        )?;
        fs::write(
            composer_dir.join("autoload_psr4.php"),
            "<?php\n$vendorDir = dirname(__DIR__);\n$baseDir = dirname($vendorDir);\nreturn array(\n    'Psr\\\\Http\\\\Message\\\\' => array($vendorDir . '/psr/http-message/src'),\n);\n",
        )?;

        let app_file = dir.path().join("src/UrlResolver.php");
        fs::create_dir_all(app_file.parent().ok_or("missing src parent")?)?;
        let app_src = "<?php\nnamespace App;\n\nuse Psr\\Http\\Message\\ServerRequestInterface;\n\nclass UrlResolver\n{\n    public static function resolveRequestUrl(ServerRequestInterface $request): string\n    {\n        $params = $request->getQueryParams();\n        return '';\n    }\n}\n";
        fs::write(&app_file, app_src)?;

        let index = SymbolIndex::build_for_project(dir.path());

        // Clicking `ServerRequestInterface` in the signature resolves into `vendor/` with exact line.
        let iface_off = app_src
            .find("ServerRequestInterface $request")
            .ok_or("missing ServerRequestInterface")?;
        let (_, hits) = index
            .resolve_definition(Some(&app_file), app_src, iface_off + 5, LanguageId::Php)
            .ok_or("expected vendor interface resolution")?;
        let first = hits.first().ok_or("missing interface hit")?;
        assert_eq!(first.path, psr_file);
        assert_eq!(
            first.relative_path,
            "vendor/psr/http-message/src/ServerRequestInterface.php"
        );
        assert_eq!(first.line, 4);
        assert_eq!(first.kind, SymbolKind::Interface);

        // Clicking `$request->getQueryParams()` resolves to the method on ServerRequestInterface.
        let method_off = app_src
            .find("getQueryParams")
            .ok_or("missing getQueryParams")?;
        let (_, m_hits) = index
            .resolve_definition(Some(&app_file), app_src, method_off + 3, LanguageId::Php)
            .ok_or("expected vendor method resolution")?;
        let m_first = m_hits.first().ok_or("missing method hit")?;
        assert_eq!(m_first.path, psr_file);
        assert_eq!(m_first.line, 6);
        assert_eq!(m_first.kind, SymbolKind::Method);

        // Clicking `$request` resolves to its type (`ServerRequestInterface`), and clicking
        // an untyped variable `$params` does not show unrelated project methods.
        let var_off = app_src
            .find("$request->getQueryParams")
            .ok_or("missing $request")?;
        let (_, var_hits) = index
            .resolve_definition(Some(&app_file), app_src, var_off + 2, LanguageId::Php)
            .ok_or("expected typed variable resolution")?;
        assert_eq!(var_hits.first().map(|h| &h.path), Some(&psr_file));

        let untyped_off = app_src.find("$params").ok_or("missing $params")?;
        assert!(
            index
                .resolve_definition(Some(&app_file), app_src, untyped_off + 2, LanguageId::Php)
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn markdown_and_cross_language_words_do_not_resolve_code_symbols() -> Result<(), Box<dyn Error>>
    {
        let dir = tempdir()?;
        let php_file = dir.path().join("Language.php");
        let md_file = dir.path().join("FEATURES.md");
        let ts_file = dir.path().join("app.ts");
        fs::write(&php_file, "<?php\nclass Language {}\n")?;
        let md_src = "# Features\n\nLanguage support works out of the box.\n";
        fs::write(&md_file, md_src)?;
        let ts_src = "const label = Language;\n";
        fs::write(&ts_file, ts_src)?;

        let index = SymbolIndex::build_for_project(dir.path());

        // Markdown prose must never link words like "Language" to code symbols.
        let md_off = md_src.find("Language").ok_or("missing Language in md")?;
        assert!(
            index
                .resolve_definition(Some(&md_file), md_src, md_off + 2, LanguageId::Markdown)
                .is_none()
        );

        // TypeScript must not jump to an unrelated PHP class of the same name.
        let ts_off = ts_src.find("Language").ok_or("missing Language in ts")?;
        assert!(
            index
                .resolve_definition(Some(&ts_file), ts_src, ts_off + 2, LanguageId::TypeScript)
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn incremental_update_file_adds_replaces_and_removes_symbols_reusing_slots()
    -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let a = dir.path().join("alpha.rs");
        let b = dir.path().join("beta.rs");
        fs::write(&a, "pub fn first_fn() {}\n")?;
        fs::write(&b, "pub fn second_fn() {}\n")?;

        let mut index = SymbolIndex::build_for_project(dir.path());
        assert_eq!(index.total_symbols(), 2);
        assert_eq!(index.symbols_by_name("first_fn").count(), 1);

        // Modify alpha.rs: old symbol disappears, new symbol appears.
        fs::write(&a, "pub fn renamed_fn() {}\npub struct AlphaData;\n")?;
        index.update_file(&a);
        assert_eq!(index.total_symbols(), 3);
        assert_eq!(index.symbols_by_name("first_fn").count(), 0);
        assert_eq!(index.symbols_by_name("renamed_fn").count(), 1);
        assert_eq!(index.symbols_by_name("AlphaData").count(), 1);

        // Delete beta.rs: its slot is freed and symbols removed.
        fs::remove_file(&b)?;
        index.update_file(&b);
        assert_eq!(index.total_symbols(), 2);
        assert_eq!(index.symbols_by_name("second_fn").count(), 0);

        // Add gamma.rs: reuses the freed file slot without unbounded growth.
        let slots_before = index.files.len();
        let c = dir.path().join("gamma.rs");
        fs::write(&c, "pub fn third_fn() {}\n")?;
        index.update_files(&[c]);
        assert_eq!(index.files.len(), slots_before);
        assert_eq!(index.symbols_by_name("third_fn").count(), 1);
        Ok(())
    }
}
