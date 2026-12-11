use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use creso_core::{AppConfig, LanguageId};
use creso_projects::{SymbolCompletion, SymbolIndex, SymbolKind};
use lsp_types::{CompletionItem, CompletionItemKind};

use super::{
    MAX_SYMBOL_COMPLETIONS, SymbolLookup, SymbolMatches, shorten_path, symbols_enabled,
    word_and_symbol_items,
};

fn symbol(name: &str, kind: SymbolKind, path: &str, others: usize) -> SymbolCompletion {
    SymbolCompletion {
        name: name.to_owned(),
        kind,
        relative_path: path.to_owned(),
        other_definitions: others,
    }
}

fn labels(items: &[CompletionItem]) -> Vec<&str> {
    items.iter().map(|item| item.label.as_str()).collect()
}

#[test]
fn words_come_first_and_shared_names_appear_once() {
    let words = vec!["render_tab".to_owned(), "render".to_owned()];
    let matches = SymbolMatches {
        per_word: vec![
            None,
            Some(symbol("render", SymbolKind::Function, "src/view.rs", 1)),
        ],
        symbols: vec![
            symbol("render", SymbolKind::Function, "src/view.rs", 1),
            symbol("Renderer", SymbolKind::Struct, "src/gpu.rs", 0),
        ],
    };
    let items = word_and_symbol_items(words, matches);
    assert_eq!(labels(&items), ["render_tab", "render", "Renderer"]);

    let kinds: Vec<_> = items.iter().map(|item| item.kind).collect();
    assert_eq!(
        kinds,
        [
            Some(CompletionItemKind::TEXT),
            Some(CompletionItemKind::FUNCTION),
            Some(CompletionItemKind::STRUCT),
        ]
    );
    let details: Vec<_> = items.iter().map(|item| item.detail.as_deref()).collect();
    assert_eq!(
        details,
        [
            None,
            Some("fn · src/view.rs +1"),
            Some("struct · src/gpu.rs")
        ]
    );
}

#[test]
fn without_symbols_the_words_stay_as_today() {
    let items = word_and_symbol_items(vec!["alpha".to_owned()], SymbolMatches::default());
    assert_eq!(labels(&items), ["alpha"]);
    assert_eq!(
        items.first().and_then(|item| item.kind),
        Some(CompletionItemKind::TEXT)
    );
    assert_eq!(items.first().and_then(|item| item.detail.clone()), None);
}

#[test]
fn symbol_tail_is_capped() {
    let symbols = (0..MAX_SYMBOL_COMPLETIONS + 10)
        .map(|n| symbol(&format!("item_{n}"), SymbolKind::Const, "src/a.rs", 0))
        .collect();
    let matches = SymbolMatches {
        per_word: Vec::new(),
        symbols,
    };
    let items = word_and_symbol_items(vec!["item".to_owned()], matches);
    assert_eq!(items.len(), 1 + MAX_SYMBOL_COMPLETIONS);
}

#[test]
fn long_paths_keep_their_end() {
    assert_eq!(shorten_path("src/main.rs", 40), "src/main.rs");
    assert_eq!(
        shorten_path("crates/creso-ui/src/workspace/editor.rs", 22),
        "…/workspace/editor.rs"
    );
    assert_eq!(
        shorten_path("very_long_file_name_without_dirs.rs", 10),
        "…_dirs.rs"
    );
}

#[test]
fn setting_needs_symbol_navigation_too() {
    let mut config = AppConfig::default();
    assert!(symbols_enabled(&config));
    config.symbol_completions = false;
    assert!(!symbols_enabled(&config));
    config.symbol_completions = true;
    config.symbol_navigation = false;
    assert!(!symbols_enabled(&config));
}

#[test]
fn lookup_offers_nothing_until_the_project_index_is_built() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    fs::write(
        dir.path().join("lib.rs"),
        "pub fn render_view() {}\npub struct Renderer;\n",
    )?;
    let index = Arc::new(RwLock::new(SymbolIndex::default()));
    let lookup = SymbolLookup {
        index: Arc::clone(&index),
        root: dir.path().to_path_buf(),
        language: LanguageId::Rust,
    };
    let words = vec!["render_view".to_owned()];
    assert_eq!(lookup.find(&words, "ren").symbols, Vec::new());

    let built = SymbolIndex::build_for_project(dir.path(), true);
    *index.write().map_err(|_| "poisoned")? = built;
    let matches = lookup.find(&words, "ren");
    let names: Vec<_> = matches.symbols.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["render_view", "Renderer"]);
    assert_eq!(
        matches
            .per_word
            .first()
            .and_then(Option::as_ref)
            .map(|s| s.kind),
        Some(SymbolKind::Function)
    );

    let other_project = SymbolLookup {
        index,
        root: PathBuf::from("/elsewhere"),
        language: LanguageId::Rust,
    };
    assert_eq!(other_project.find(&words, "ren").symbols, Vec::new());
    Ok(())
}
