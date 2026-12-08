//! Project symbols in the completion menu: the background index lookup and the merge with the
//! buffer words.

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use creso_core::{AppConfig, DocumentId, LanguageId};
use creso_projects::{SymbolCompletion, SymbolIndex, SymbolKind};
use lsp_types::{CompletionItem, CompletionItemKind};

use crate::workspace::CresoWorkspace;

/// Most project symbols listed after the buffer words.
pub(super) const MAX_SYMBOL_COMPLETIONS: usize = 30;

/// Longest file path (in characters) shown next to a symbol before its start is cut off.
const MAX_DETAIL_PATH_CHARS: usize = 40;

/// Whether the completion menu offers project symbols under `config`.
const fn symbols_enabled(config: &AppConfig) -> bool {
    config.symbol_navigation && config.symbol_completions
}

/// What a background completion task needs to look up project symbols for one document.
pub(super) struct SymbolLookup {
    index: Arc<RwLock<SymbolIndex>>,
    /// Project root the index must belong to; any other index is still being built.
    root: PathBuf,
    language: LanguageId,
}

/// Project symbols found for one completion request.
#[derive(Debug, Default)]
pub(super) struct SymbolMatches {
    /// Symbol details for each buffer word, in the same order (`None`: not a project symbol).
    per_word: Vec<Option<SymbolCompletion>>,
    /// Symbols starting with the prefix, best first.
    symbols: Vec<SymbolCompletion>,
}

impl SymbolLookup {
    /// Captures the lookup on the UI thread without touching the index lock. Returns `None`
    /// when the setting is off, no project is open, or `doc_id` is not an open document of the
    /// project (untitled documents count as part of it).
    pub(super) fn for_document(workspace: &CresoWorkspace, doc_id: DocumentId) -> Option<Self> {
        if !symbols_enabled(&workspace.config) {
            return None;
        }
        let root = workspace.explorer.root_path()?;
        let document = workspace.tabs.document(doc_id)?;
        if document.path().is_some_and(|path| !path.starts_with(root)) {
            return None;
        }
        Some(Self {
            index: Arc::clone(&workspace.symbols.index),
            root: root.to_path_buf(),
            language: document.language(),
        })
    }

    /// Looks up `words` and `prefix` in the index. Runs on the background executor.
    ///
    /// Offers nothing while an index update holds the lock, so typing never waits on its disk
    /// reads; the next key press sees the updated index.
    pub(super) fn find(&self, words: &[String], prefix: &str) -> SymbolMatches {
        let Ok(index) = self.index.try_read() else {
            return SymbolMatches::default();
        };
        if index.root() != self.root.as_path() {
            return SymbolMatches::default();
        }
        SymbolMatches {
            per_word: words
                .iter()
                .map(|word| index.symbol_completion(word, self.language))
                .collect(),
            symbols: index.complete_symbols(
                prefix,
                self.language,
                MAX_SYMBOL_COMPLETIONS.saturating_add(words.len()),
            ),
        }
    }
}

/// Builds the buffer-word items followed by the project symbols.
///
/// A buffer word that is also a symbol keeps its place and shows the symbol's kind and file;
/// it is not listed again among the symbols.
pub(super) fn word_and_symbol_items(
    words: Vec<String>,
    matches: SymbolMatches,
) -> Vec<CompletionItem> {
    let SymbolMatches {
        mut per_word,
        symbols,
    } = matches;
    let symbol_items: Vec<CompletionItem> = {
        let word_set: HashSet<&str> = words.iter().map(String::as_str).collect();
        symbols
            .into_iter()
            .filter(|symbol| !word_set.contains(symbol.name.as_str()))
            .take(MAX_SYMBOL_COMPLETIONS)
            .map(|symbol| symbol_item(symbol.name.clone(), &symbol))
            .collect()
    };
    per_word.resize(words.len(), None);
    let mut items = Vec::with_capacity(words.len() + symbol_items.len());
    items.extend(
        words
            .into_iter()
            .zip(per_word)
            .map(|(word, symbol)| match symbol {
                Some(symbol) => symbol_item(word, &symbol),
                None => CompletionItem {
                    label: word,
                    kind: Some(CompletionItemKind::TEXT),
                    ..Default::default()
                },
            }),
    );
    items.extend(symbol_items);
    items
}

fn symbol_item(label: String, symbol: &SymbolCompletion) -> CompletionItem {
    CompletionItem {
        label,
        kind: Some(item_kind(symbol.kind)),
        detail: Some(symbol_detail(symbol)),
        ..Default::default()
    }
}

/// Muted text next to a symbol: its kind and the file it comes from, e.g. `fn · src/app.rs +2`.
fn symbol_detail(symbol: &SymbolCompletion) -> String {
    let path = shorten_path(&symbol.relative_path, MAX_DETAIL_PATH_CHARS);
    let badge = symbol.kind.badge();
    match symbol.other_definitions {
        0 => format!("{badge} · {path}"),
        more => format!("{badge} · {path} +{more}"),
    }
}

const fn item_kind(kind: SymbolKind) -> CompletionItemKind {
    match kind {
        SymbolKind::Class => CompletionItemKind::CLASS,
        SymbolKind::Interface | SymbolKind::Trait => CompletionItemKind::INTERFACE,
        SymbolKind::Enum => CompletionItemKind::ENUM,
        SymbolKind::Struct => CompletionItemKind::STRUCT,
        SymbolKind::Type => CompletionItemKind::TYPE_PARAMETER,
        SymbolKind::Function => CompletionItemKind::FUNCTION,
        SymbolKind::Method => CompletionItemKind::METHOD,
        SymbolKind::Const => CompletionItemKind::CONSTANT,
        SymbolKind::Module => CompletionItemKind::MODULE,
    }
}

/// Cuts the start of `path` so it fits in `max_chars`, keeping whole trailing components where
/// possible (`…/views/editor.rs`).
fn shorten_path(path: &str, max_chars: usize) -> Cow<'_, str> {
    let count = path.chars().count();
    if count <= max_chars {
        return Cow::Borrowed(path);
    }
    let keep = max_chars.saturating_sub(2).max(1);
    let tail: String = path.chars().skip(count.saturating_sub(keep)).collect();
    match tail.split_once('/') {
        Some((_, rest)) if !rest.is_empty() => Cow::Owned(format!("…/{rest}")),
        _ => Cow::Owned(format!("…{tail}")),
    }
}

#[cfg(test)]
mod tests;
