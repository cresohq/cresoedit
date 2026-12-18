//! Tests for Quick Open query parsing and `@symbol` filtering.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_core::{Document, DocumentId, LanguageId};
use creso_projects::{SymbolDef, extract_file_symbols};

use super::{
    QuickOpenMode, filter_file_symbols, format_quick_open_location_label, match_standalone_tabs,
    parse_quick_open_mode,
};

#[test]
fn parses_line_symbol_and_file_line_queries() {
    assert_eq!(
        parse_quick_open_mode(":42"),
        QuickOpenMode::GoToLine {
            line: Some(42),
            column: None,
        }
    );
    assert_eq!(
        parse_quick_open_mode(":42:10"),
        QuickOpenMode::GoToLine {
            line: Some(42),
            column: Some(10),
        }
    );
    assert_eq!(
        parse_quick_open_mode("@createOrder"),
        QuickOpenMode::FileSymbols("createOrder")
    );
    assert_eq!(
        parse_quick_open_mode("#OrderService"),
        QuickOpenMode::ProjectSymbols("OrderService")
    );
    assert_eq!(
        parse_quick_open_mode("!todo login"),
        QuickOpenMode::Markers("todo login")
    );
    assert_eq!(parse_quick_open_mode(" ! "), QuickOpenMode::Markers(""));
    assert_eq!(
        parse_quick_open_mode("OrderController.php:128"),
        QuickOpenMode::File {
            query: "OrderController.php",
            line: Some(128),
            column: None,
        }
    );
    assert_eq!(
        parse_quick_open_mode("OrderController.php:128:9"),
        QuickOpenMode::File {
            query: "OrderController.php",
            line: Some(128),
            column: Some(9),
        }
    );
    assert_eq!(
        parse_quick_open_mode("OrderController.php"),
        QuickOpenMode::File {
            query: "OrderController.php",
            line: None,
            column: None,
        }
    );
}

#[test]
fn standalone_tab_matches_preserve_line_and_column_coordinates() -> Result<(), &'static str> {
    let foo = Document::new_at_path(DocumentId::new(1), PathBuf::from("/tmp/foo.rs"));
    let bar = Document::new_at_path(DocumentId::new(2), PathBuf::from("/tmp/bar.rs"));
    let docs = [&foo, &bar];

    let QuickOpenMode::File {
        query,
        line,
        column,
    } = parse_quick_open_mode("foo.rs:42:7")
    else {
        return Err("expected file mode");
    };
    let matches = match_standalone_tabs(docs, query, line, column, 14);
    assert_eq!(matches.len(), 1);
    assert_eq!(
        matches.first().map(|(doc, l, c)| (doc.id(), *l, *c)),
        Some((DocumentId::new(1), Some(42), Some(7)))
    );
    assert_eq!(
        format_quick_open_location_label("Rust", Some(42), None),
        ":42 · Rust"
    );
    assert_eq!(
        format_quick_open_location_label("Rust", Some(42), Some(7)),
        ":42:7 · Rust"
    );
    assert_eq!(format_quick_open_location_label("Rust", None, None), "Rust");
    Ok(())
}

fn sample_symbols() -> Arc<[SymbolDef]> {
    let source = "struct OrderService;\n\nimpl OrderService {\n    fn create_order() {}\n    fn cancel() {}\n}\n\nfn order() {}\n\nfn unrelated() {}\n";
    extract_file_symbols(
        Path::new("/tmp/orders.rs"),
        "orders.rs",
        LanguageId::Rust,
        source,
    )
    .into()
}

fn names(symbols: &[SymbolDef]) -> Vec<&str> {
    symbols.iter().map(|sym| sym.name.as_str()).collect()
}

#[test]
fn file_symbol_filter_ranks_exact_prefix_contains_and_container_matches() {
    let symbols = sample_symbols();
    assert_eq!(
        names(&filter_file_symbols(&symbols, "order", 14)),
        [
            "order",
            "OrderService",
            "OrderService",
            "create_order",
            "cancel"
        ]
    );
    assert_eq!(
        names(&filter_file_symbols(&symbols, "  ", 2)),
        names(symbols.get(..2).unwrap_or_default())
    );
    assert_eq!(filter_file_symbols(&symbols, "order", 1).len(), 1);
    assert!(filter_file_symbols(&symbols, "missing", 14).is_empty());
}

/// Regression test for #396: typing an `@` filter reuses the symbols the editor analysis
/// already extracted instead of parsing the file again for every query.
#[test]
fn changing_only_the_filter_reuses_the_shared_symbols() {
    let symbols = sample_symbols();
    let before: Vec<SymbolDef> = symbols.iter().cloned().collect();
    for query in ["o", "or", "ord", "orde", "order", "cancel", ""] {
        let hits = filter_file_symbols(&symbols, query, 14);
        assert!(hits.iter().all(|hit| symbols.contains(hit)), "{query}");
    }
    assert_eq!(Arc::strong_count(&symbols), 1);
    assert_eq!(*symbols, *before);
}
