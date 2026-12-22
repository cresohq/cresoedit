use std::path::PathBuf;

use creso_core::LanguageId;
use proptest::prelude::*;

use super::super::{SymbolDef, SymbolIndex, SymbolKind};
use super::MAX_SYMBOL_COMPLETION_NAMES;

fn def(name: &str, kind: SymbolKind, file: &str, language: LanguageId, line: usize) -> SymbolDef {
    SymbolDef {
        name: name.to_owned(),
        qualified_name: None,
        kind,
        path: PathBuf::from("/project").join(file).into(),
        relative_path: file.into(),
        line,
        column: 1,
        signature: name.to_owned(),
        language,
        container: None,
    }
}

fn rust(name: &str, kind: SymbolKind, file: &str, line: usize) -> SymbolDef {
    def(name, kind, file, LanguageId::Rust, line)
}

fn index_with(files: Vec<(&str, Vec<SymbolDef>)>) -> SymbolIndex {
    let mut index = SymbolIndex::default();
    for (file, symbols) in files {
        index.insert_file_symbols(PathBuf::from("/project").join(file), symbols);
    }
    index
}

fn names(index: &SymbolIndex, prefix: &str, language: LanguageId, limit: usize) -> Vec<String> {
    index
        .complete_symbols(prefix, language, limit)
        .into_iter()
        .map(|hit| hit.name)
        .collect()
}

#[test]
fn prefix_lookup_ranks_case_matches_then_shorter_names() {
    let index = index_with(vec![(
        "src/lib.rs",
        vec![
            rust("parse_config", SymbolKind::Function, "src/lib.rs", 1),
            rust("Parser", SymbolKind::Struct, "src/lib.rs", 2),
            rust("parse", SymbolKind::Function, "src/lib.rs", 3),
            rust("PARSE_LIMIT", SymbolKind::Const, "src/lib.rs", 4),
            rust("render", SymbolKind::Function, "src/lib.rs", 5),
        ],
    )]);
    assert_eq!(
        names(&index, "par", LanguageId::Rust, 10),
        ["parse", "parse_config", "Parser", "PARSE_LIMIT"]
    );
    // The typed word itself has nothing left to complete.
    assert_eq!(
        names(&index, "parse", LanguageId::Rust, 10),
        ["parse_config", "Parser", "PARSE_LIMIT"]
    );
    assert_eq!(
        names(&index, "par", LanguageId::Rust, 2),
        ["parse", "parse_config"]
    );
    assert_eq!(
        names(&index, "", LanguageId::Rust, 10),
        Vec::<String>::new()
    );
    assert_eq!(
        names(&index, "par", LanguageId::Rust, 0),
        Vec::<String>::new()
    );
    assert_eq!(
        names(&index, "zzz", LanguageId::Rust, 10),
        Vec::<String>::new()
    );
}

#[test]
fn skips_methods_and_modules() {
    let index = index_with(vec![(
        "src/lib.rs",
        vec![
            rust("load_method", SymbolKind::Method, "src/lib.rs", 1),
            rust("loader", SymbolKind::Module, "src/lib.rs", 2),
            rust("load_file", SymbolKind::Function, "src/lib.rs", 3),
        ],
    )]);
    assert_eq!(names(&index, "load", LanguageId::Rust, 10), ["load_file"]);
    assert_eq!(
        index.symbol_completion("load_method", LanguageId::Rust),
        None
    );
}

#[test]
fn offers_only_the_language_family_in_code_files() {
    let index = index_with(vec![
        (
            "src/lib.rs",
            vec![rust("use_rust", SymbolKind::Function, "src/lib.rs", 1)],
        ),
        (
            "web/hooks.js",
            vec![def(
                "useState",
                SymbolKind::Function,
                "web/hooks.js",
                LanguageId::JavaScript,
                1,
            )],
        ),
    ]);
    assert_eq!(names(&index, "use", LanguageId::Rust, 10), ["use_rust"]);
    assert_eq!(names(&index, "use", LanguageId::Tsx, 10), ["useState"]);
    assert_eq!(
        names(&index, "use", LanguageId::Markdown, 10),
        ["useState", "use_rust"]
    );
}

#[test]
fn shows_one_entry_per_name_with_the_first_definition() {
    let index = index_with(vec![
        (
            "src/b.rs",
            vec![rust("Config", SymbolKind::Struct, "src/b.rs", 9)],
        ),
        (
            "src/a.rs",
            vec![
                rust("Config", SymbolKind::Type, "src/a.rs", 4),
                rust("Config", SymbolKind::Struct, "src/a.rs", 2),
            ],
        ),
    ]);
    let hits = index.complete_symbols("Con", LanguageId::Rust, 10);
    assert_eq!(hits.len(), 1);
    let hit = hits.first();
    assert_eq!(hit.map(|hit| hit.relative_path.as_str()), Some("src/a.rs"));
    assert_eq!(hit.map(|hit| hit.kind), Some(SymbolKind::Struct));
    assert_eq!(hit.map(|hit| hit.other_definitions), Some(2));
    assert_eq!(
        index.symbol_completion("Config", LanguageId::Rust),
        hit.cloned()
    );
    assert_eq!(index.symbol_completion("config", LanguageId::Rust), None);
}

#[test]
fn incremental_updates_reach_the_prefix_lookup() {
    let mut index = index_with(vec![(
        "src/a.rs",
        vec![rust("fetch_user", SymbolKind::Function, "src/a.rs", 1)],
    )]);
    assert_eq!(names(&index, "fetch", LanguageId::Rust, 10), ["fetch_user"]);
    index.remove_file(&PathBuf::from("/project/src/a.rs"));
    assert_eq!(
        names(&index, "fetch", LanguageId::Rust, 10),
        Vec::<String>::new()
    );
    index.insert_file_symbols(
        PathBuf::from("/project/src/a.rs"),
        vec![rust("fetch_team", SymbolKind::Function, "src/a.rs", 1)],
    );
    assert_eq!(names(&index, "fetch", LanguageId::Rust, 10), ["fetch_team"]);
}

#[test]
fn lookup_stops_after_the_name_limit() {
    let symbols: Vec<SymbolDef> = (0..MAX_SYMBOL_COMPLETION_NAMES + 500)
        .map(|n| {
            rust(
                &format!("item_{n:05}"),
                SymbolKind::Const,
                "src/a.rs",
                n + 1,
            )
        })
        .collect();
    let index = index_with(vec![("src/a.rs", symbols)]);
    let hits = index.complete_symbols("item", LanguageId::Rust, usize::MAX);
    assert_eq!(hits.len(), MAX_SYMBOL_COMPLETION_NAMES);
}

#[test]
fn skipped_definitions_do_not_use_up_the_name_limit() {
    // Methods named `get_…` sort before `getZone` and are never offered.
    let mut symbols: Vec<SymbolDef> = (0..MAX_SYMBOL_COMPLETION_NAMES + 500)
        .map(|n| {
            rust(
                &format!("get_{n:05}"),
                SymbolKind::Method,
                "src/a.rs",
                n + 1,
            )
        })
        .collect();
    symbols.push(rust("getZone", SymbolKind::Function, "src/a.rs", 1));
    let index = index_with(vec![("src/a.rs", symbols)]);
    assert_eq!(names(&index, "get", LanguageId::Rust, 10), ["getZone"]);
}

proptest! {
    #[test]
    fn prefix_lookup_matches_a_full_scan(
        raw_names in proptest::collection::vec("[a-cA-C_]{1,5}", 0..40),
        prefix in "[a-cA-C]{1,2}",
    ) {
        let symbols: Vec<SymbolDef> = raw_names
            .iter()
            .enumerate()
            .map(|(line, name)| rust(name, SymbolKind::Function, "src/a.rs", line + 1))
            .collect();
        let index = index_with(vec![("src/a.rs", symbols)]);
        let mut got = names(&index, &prefix, LanguageId::Rust, usize::MAX);
        got.sort();
        let folded = prefix.to_lowercase();
        let mut expected: Vec<String> = raw_names
            .iter()
            .filter(|name| **name != prefix && name.to_lowercase().starts_with(&folded))
            .cloned()
            .collect();
        expected.sort();
        expected.dedup();
        prop_assert_eq!(got, expected);
    }
}
