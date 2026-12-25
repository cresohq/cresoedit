//! Lightweight, zero-LSP project symbol index and Go-to-Definition resolver.
//!
//! Indexes classes, interfaces, traits, enums, structs, functions, methods, and constants in
//! parallel without spawning any external language server. Includes first-class PHP support
//! (`namespace`, `use ... as ...`, and `composer.json` PSR-4 autoloading) alongside Rust,
//! TypeScript/JavaScript, Python, Go, and other languages.

mod completion;
mod composer;
mod extract;
mod incremental;
mod resolve;

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use creso_core::LanguageId;
use ignore::{WalkBuilder, WalkState};

use crate::skip::is_always_skipped_entry_name;
use crate::tree::relative_display_path;
use crate::walk_threads::walk_threads;
use composer::ComposerAutoload;

pub use completion::{MAX_SYMBOL_COMPLETION_NAMES, MAX_SYMBOL_COMPLETION_SCAN, SymbolCompletion};
pub use extract::{active_symbols_at_line, extract_file_symbols};
pub use incremental::SymbolIndexChanges;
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
    /// Absolute path to the defining file, shared by all symbols of the file.
    pub path: Arc<Path>,
    /// Forward-slash relative path from the project root, shared like `path`.
    pub relative_path: Arc<str>,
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
/// The table is sorted by case-folded name, so it serves both exact Go-to-Definition lookups and
/// prefix lookups for the completion menu without scanning the whole index.
#[derive(Debug, Default, Clone)]
pub struct SymbolIndex {
    pub(crate) root: PathBuf,
    files: Vec<Option<Vec<SymbolDef>>>,
    file_ids: HashMap<PathBuf, u32>,
    free_file_ids: Vec<u32>,
    /// Symbol references keyed by [`fold_symbol_name`] of their short name.
    by_folded_name: BTreeMap<String, Vec<SymbolRef>>,
    /// PHP Composer PSR-4 and classmap autoloading (`composer.json` + `vendor/composer/autoload_*.php`).
    pub(crate) composer: ComposerAutoload,
    /// Whether ignored files are indexed too ("show ignored files"); incremental updates use the
    /// same rules as the build.
    include_ignored: bool,
}

impl SymbolIndex {
    /// Builds a fresh symbol index for `root` by walking its source files in parallel.
    ///
    /// With `respect_gitignore`, files matched by `.gitignore`, `.ignore`, the global excludes, or
    /// `.git/info/exclude` are skipped, like in the Explorer; without it they are indexed too.
    pub fn build_for_project(root: &Path, respect_gitignore: bool) -> Self {
        let composer = ComposerAutoload::load(root);
        let include_ignored = !respect_gitignore;
        let entries = scan_symbol_files(root, None, include_ignored);
        let mut index = Self {
            root: root.to_path_buf(),
            files: Vec::with_capacity(entries.len()),
            file_ids: HashMap::with_capacity(entries.len()),
            free_file_ids: Vec::new(),
            by_folded_name: BTreeMap::new(),
            composer,
            include_ignored,
        };
        for (path, symbols) in entries {
            index.insert_file_symbols(path, symbols);
        }
        index
    }

    /// Project root directory this index was built for.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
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
            let key = fold_symbol_name(&sym.name);
            if let Some(bucket) = self.by_folded_name.get_mut(&key) {
                bucket.retain(|entry| entry.file_id != file_id);
                if bucket.is_empty() {
                    self.by_folded_name.remove(&key);
                }
            }
        }
    }

    /// Returns the total number of indexed symbol definitions across the project.
    #[cfg(test)]
    pub(crate) fn total_symbols(&self) -> usize {
        self.files.iter().flatten().map(Vec::len).sum()
    }

    /// Iterates over all indexed symbol definitions matching exact short `name`.
    pub(crate) fn symbols_by_name<'a>(
        &'a self,
        name: &'a str,
    ) -> impl Iterator<Item = &'a SymbolDef> + 'a {
        self.by_folded_name
            .get(&fold_symbol_name(name))
            .into_iter()
            .flat_map(|refs| refs.iter())
            .filter_map(|sym_ref| self.symbol(*sym_ref))
            .filter(move |sym| sym.name == name)
    }

    /// Looks up the definition a compact reference points at.
    fn symbol(&self, sym_ref: SymbolRef) -> Option<&SymbolDef> {
        self.files
            .get(sym_ref.file_id as usize)
            .and_then(Option::as_ref)
            .and_then(|symbols| symbols.get(sym_ref.symbol_idx as usize))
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
            self.by_folded_name
                .entry(fold_symbol_name(&sym.name))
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

/// Walks `root` in parallel and extracts the symbols of every indexable source file.
///
/// Applies `.gitignore`/`.ignore`/global/exclude rules (unless `include_ignored`), the
/// always-skipped names, the file size cap, and [`MAX_INDEXED_FILES`]. With `targets`, the walk only enters the targets and their
/// ancestors, so files at or below a target are judged by exactly the same rules as in a full walk.
fn scan_symbol_files(
    root: &Path,
    targets: Option<Arc<[PathBuf]>>,
    include_ignored: bool,
) -> Vec<(PathBuf, Vec<SymbolDef>)> {
    let collected: Mutex<Vec<(PathBuf, Vec<SymbolDef>)>> = Mutex::new(Vec::new());
    let file_count = AtomicUsize::new(0);

    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false)
        .require_git(false)
        .ignore(!include_ignored)
        .git_ignore(!include_ignored)
        .git_global(!include_ignored)
        .git_exclude(!include_ignored)
        .threads(walk_threads())
        .filter_entry(move |entry| {
            if entry.depth() == 0 {
                return true;
            }
            if is_always_skipped_entry_name(entry.file_name()) {
                return false;
            }
            targets.as_deref().is_none_or(|targets| {
                let path = entry.path();
                targets
                    .iter()
                    .any(|target| target.starts_with(path) || path.starts_with(target))
            })
        });

    builder.build_parallel().run(|| {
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
            if file_count.fetch_add(1, Ordering::Relaxed) >= MAX_INDEXED_FILES {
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
            let rel = relative_display_path(&path, root);
            let mut symbols = extract_file_symbols(&path, &rel, language, &source);
            symbols.shrink_to_fit();
            if !symbols.is_empty()
                && let Ok(mut guard) = collected.lock()
            {
                guard.push((path, symbols));
            }
            WalkState::Continue
        })
    });

    collected.into_inner().unwrap_or_default()
}

/// Case-folded lookup key of a symbol name (exact lookups compare the original name afterwards).
fn fold_symbol_name(name: &str) -> String {
    name.to_lowercase()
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
            | LanguageId::Fish
    )
}

#[cfg(test)]
mod tests;
