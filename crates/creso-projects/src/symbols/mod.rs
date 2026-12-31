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
mod names;
mod packed;
mod resolve;

use std::fs::File;
use std::io::Read;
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
use names::SymbolRef;
use packed::{FileSymbols, SymbolPacker, SymbolView};

pub use completion::{MAX_SYMBOL_COMPLETION_NAMES, MAX_SYMBOL_COMPLETION_SCAN, SymbolCompletion};
pub use extract::packs::{PackSymbol, PackSymbolQuery, set_pack_symbol_query};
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

impl SymbolDef {
    fn into_target(self, score: i32) -> DefinitionTarget {
        DefinitionTarget {
            path: self.path.to_path_buf(),
            relative_path: self.relative_path.to_string(),
            line: self.line,
            column: self.column,
            name: self.name,
            signature: self.signature,
            kind: self.kind,
            score,
        }
    }
}

/// In-memory project symbol index built asynchronously on a background thread.
///
/// The symbols of a file share one text buffer, and a [`SymbolDef`] is only
/// made for a result that is handed out. The name table holds 8-byte references sorted by
/// case-folded name, so it serves both exact Go-to-Definition lookups and prefix lookups for the
/// completion menu without scanning the whole index.
#[derive(Debug, Default, Clone)]
pub struct SymbolIndex {
    pub(crate) root: PathBuf,
    /// Indexed files; an empty slot is reused by the next file that is added.
    files: Vec<Option<FileSymbols>>,
    names: Vec<SymbolRef>,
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
        let mut entries = scan_symbol_files(root, None, include_ignored);
        // The walk finds files in a different order each time.
        entries.sort_by(|a, b| a.relative_path().cmp(b.relative_path()));
        let mut index = Self {
            root: root.to_path_buf(),
            files: Vec::with_capacity(entries.len()),
            names: Vec::new(),
            composer,
            include_ignored,
        };
        index.add_files(entries);
        index
    }

    /// Project root directory this index was built for.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Removes all indexed symbols belonging to `path`.
    pub fn remove_file(&mut self, path: &Path) {
        self.remove_files_where(|indexed| indexed == path);
    }

    /// Removes the files whose absolute path `is_stale` picks.
    fn remove_files_where(&mut self, is_stale: impl Fn(&Path) -> bool) {
        let root = self.root.clone();
        let mut path = PathBuf::new();
        self.remove_files(|file| {
            file.write_path(&root, &mut path);
            is_stale(&path)
        });
    }

    /// Returns the total number of indexed symbol definitions across the project.
    #[cfg(test)]
    pub(crate) fn total_symbols(&self) -> usize {
        self.files.iter().flatten().map(FileSymbols::len).sum()
    }

    /// Searches project symbols matching `query` (case-insensitive substring/prefix ranking).
    pub fn search_symbols(&self, query: &str, limit: usize) -> Vec<SymbolDef> {
        let needle = query.trim();
        let mut scored: Vec<(i32, SymbolView<'_>)> = self
            .files
            .iter()
            .flatten()
            .flat_map(FileSymbols::iter)
            .filter_map(|sym| Some((search_score(sym, needle)?, sym)))
            .collect();
        scored.sort_by(|(a_score, a), (b_score, b)| {
            b_score
                .cmp(a_score)
                .then_with(|| a.name().len().cmp(&b.name().len()))
                .then_with(|| a.relative_path().cmp(b.relative_path()))
                .then_with(|| a.line().cmp(&b.line()))
        });
        scored
            .into_iter()
            .take(limit)
            .map(|(_, sym)| sym.to_def(&self.root))
            .collect()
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

    /// Adds or replaces a file with symbols that a test wrote by hand.
    #[cfg(test)]
    fn insert_file_symbols(&mut self, path: &Path, symbols: &[SymbolDef]) {
        self.remove_file(path);
        self.add_files([packed::testing::pack(&self.root, path, symbols)]);
    }
}

/// How well `sym` matches `needle` regardless of ASCII case; `None` when it does not.
fn search_score(sym: SymbolView<'_>, needle: &str) -> Option<i32> {
    if needle.is_empty() {
        return Some(match sym.kind() {
            SymbolKind::Class
            | SymbolKind::Interface
            | SymbolKind::Trait
            | SymbolKind::Struct
            | SymbolKind::Enum => 100,
            _ => 50,
        });
    }
    match find_ignore_ascii_case(sym.name(), needle) {
        Some(0) if sym.name().len() == needle.len() => Some(500),
        Some(0) => Some(350),
        Some(_) => Some(200),
        None => {
            find_ignore_ascii_case(sym.qualified_name()?, needle)?;
            Some(120)
        }
    }
}

/// Byte offset of the first match of `needle` in `text` regardless of ASCII case.
fn find_ignore_ascii_case(text: &str, needle: &str) -> Option<usize> {
    text.as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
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
) -> Vec<FileSymbols> {
    let collected: Mutex<Vec<FileSymbols>> = Mutex::new(Vec::new());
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
        // Reused for every file of this thread: the index outlives the walk, and short-lived
        // buffers between its parts would leave holes in the heap.
        let mut source = String::new();
        let mut packer = SymbolPacker::default();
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
            if !read_source(&path, &mut source) {
                return WalkState::Continue;
            }
            let rel = relative_display_path(&path, root);
            if let Some(file) = packer.pack_source(root, &path, &rel, language, &source)
                && let Ok(mut guard) = collected.lock()
            {
                guard.push(file);
            }
            WalkState::Continue
        })
    });

    collected.into_inner().unwrap_or_default()
}

/// Reads a source file into `source`; `false` when it is too large, unreadable, or not UTF-8.
fn read_source(path: &Path, source: &mut String) -> bool {
    source.clear();
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    file.metadata()
        .is_ok_and(|meta| meta.len() <= MAX_SYMBOL_FILE_BYTES)
        && file.read_to_string(source).is_ok()
}

/// Case-folded lookup key of a symbol name (exact lookups compare the original name afterwards).
fn fold_symbol_name(name: &str) -> String {
    name.to_lowercase()
}

/// Returns `true` when `language` supports lightweight symbol extraction and Go-to-Definition.
#[must_use]
pub const fn is_symbol_indexable_language(language: LanguageId) -> bool {
    if let LanguageId::Pack(pack) = language {
        return pack.has_symbols();
    }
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
            | LanguageId::Blood
            | LanguageId::Shell
            | LanguageId::Fish
    )
}

#[cfg(test)]
mod sample_tests;
#[cfg(test)]
mod tests;
