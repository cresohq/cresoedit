use std::path::PathBuf;

use creso_core::LanguageId;
use creso_projects::{SymbolDef, SymbolKind};
use proptest::prelude::*;

use super::{OutlineRow, active_row, build_outline_rows};

fn sym(name: &str, kind: SymbolKind, line: usize, container: Option<&str>) -> SymbolDef {
    SymbolDef {
        name: name.to_owned(),
        qualified_name: None,
        kind,
        path: PathBuf::from("/p/lib.rs"),
        relative_path: "lib.rs".to_owned(),
        line,
        column: 1,
        signature: String::new(),
        language: LanguageId::Rust,
        container: container.map(str::to_owned),
    }
}

/// `struct Foo` (1), `fn helper` (5), `const MAX` (8), `impl Foo { fn new (11), fn run (15) }`,
/// `struct Bar` (20), `impl Bar { fn new (22) }`.
fn sample() -> Vec<SymbolDef> {
    vec![
        sym("Foo", SymbolKind::Struct, 1, None),
        sym("helper", SymbolKind::Function, 5, None),
        sym("MAX", SymbolKind::Const, 8, None),
        sym("new", SymbolKind::Method, 11, Some("Foo")),
        sym("run", SymbolKind::Method, 15, Some("Foo")),
        sym("Bar", SymbolKind::Struct, 20, None),
        sym("new", SymbolKind::Method, 22, Some("Bar")),
    ]
}

fn names(rows: &[OutlineRow], symbols: &[SymbolDef]) -> Vec<(String, usize)> {
    rows.iter()
        .filter_map(|row| {
            symbols
                .get(row.symbol)
                .map(|symbol| (symbol.name.clone(), row.depth))
        })
        .collect()
}

fn owned(expected: &[(&str, usize)]) -> Vec<(String, usize)> {
    expected
        .iter()
        .map(|(name, depth)| ((*name).to_owned(), *depth))
        .collect()
}

#[test]
fn members_nest_under_their_container_in_source_order() {
    let symbols = sample();
    let rows = build_outline_rows(&symbols, "");
    assert_eq!(
        names(&rows, &symbols),
        owned(&[
            ("Foo", 0),
            ("new", 1),
            ("run", 1),
            ("helper", 0),
            ("MAX", 0),
            ("Bar", 0),
            ("new", 1),
        ])
    );
}

#[test]
fn member_without_an_earlier_container_stays_top_level() {
    let symbols = vec![
        sym("go", SymbolKind::Method, 2, Some("Later")),
        sym("Later", SymbolKind::Struct, 10, None),
        sym("orphan", SymbolKind::Method, 12, Some("Missing")),
    ];
    let rows = build_outline_rows(&symbols, "");
    assert_eq!(
        names(&rows, &symbols),
        owned(&[("go", 0), ("Later", 0), ("orphan", 0)])
    );
}

#[test]
fn nested_containers_increase_depth() {
    let symbols = vec![
        sym("app", SymbolKind::Module, 1, None),
        sym("Server", SymbolKind::Class, 2, Some("app")),
        sym("start", SymbolKind::Method, 3, Some("Server")),
    ];
    let rows = build_outline_rows(&symbols, "");
    assert_eq!(
        names(&rows, &symbols),
        owned(&[("app", 0), ("Server", 1), ("start", 2)])
    );
}

#[test]
fn redefined_container_name_uses_the_latest_earlier_one() {
    let symbols = vec![
        sym("A", SymbolKind::Class, 1, None),
        sym("first", SymbolKind::Method, 2, Some("A")),
        sym("A", SymbolKind::Class, 10, None),
        sym("second", SymbolKind::Method, 11, Some("A")),
    ];
    let rows = build_outline_rows(&symbols, "");
    assert_eq!(
        rows,
        vec![
            OutlineRow {
                symbol: 0,
                depth: 0
            },
            OutlineRow {
                symbol: 1,
                depth: 1
            },
            OutlineRow {
                symbol: 2,
                depth: 0
            },
            OutlineRow {
                symbol: 3,
                depth: 1
            },
        ]
    );
}

#[test]
fn filter_keeps_matches_and_their_ancestors_ignoring_case() {
    let symbols = sample();
    let rows = build_outline_rows(&symbols, "  RU ");
    assert_eq!(names(&rows, &symbols), owned(&[("Foo", 0), ("run", 1)]));

    let rows = build_outline_rows(&symbols, "new");
    assert_eq!(
        names(&rows, &symbols),
        owned(&[("Foo", 0), ("new", 1), ("Bar", 0), ("new", 1)])
    );

    assert_eq!(build_outline_rows(&symbols, "zzz"), Vec::new());
}

#[test]
fn empty_symbol_list_gives_no_rows() {
    assert_eq!(build_outline_rows(&[], ""), Vec::new());
    assert_eq!(active_row(&[], &[], 3), None);
}

#[test]
fn active_row_follows_the_breadcrumb_rules() {
    let symbols = sample();
    let rows = build_outline_rows(&symbols, "");
    // Rows: Foo, new, run, helper, MAX, Bar, new(Bar).
    assert_eq!(active_row(&rows, &symbols, 1), Some(0));
    assert_eq!(active_row(&rows, &symbols, 6), Some(3), "inside helper");
    // A const does not change the active symbol: still `helper`.
    assert_eq!(active_row(&rows, &symbols, 9), Some(3));
    // A method whose container is not the current block keeps the last top-level symbol and adds
    // the member, as in the breadcrumbs.
    assert_eq!(active_row(&rows, &symbols, 12), Some(1), "Foo::new");
    assert_eq!(active_row(&rows, &symbols, 16), Some(2), "Foo::run");
    assert_eq!(active_row(&rows, &symbols, 30), Some(6), "Bar::new");
}

#[test]
fn active_row_before_the_first_symbol_is_none() {
    let symbols = vec![sym("late", SymbolKind::Function, 10, None)];
    let rows = build_outline_rows(&symbols, "");
    assert_eq!(active_row(&rows, &symbols, 3), None);
}

#[test]
fn active_row_falls_back_to_the_container_when_the_member_is_filtered_out() {
    let symbols = sample();
    let rows = build_outline_rows(&symbols, "help");
    assert_eq!(names(&rows, &symbols), owned(&[("helper", 0)]));
    // The breadcrumb chain on line 12 is `helper › new`; `new` is hidden.
    assert_eq!(active_row(&rows, &symbols, 12), Some(0));
}

fn arb_symbols() -> impl Strategy<Value = Vec<SymbolDef>> {
    let kinds = prop_oneof![
        Just(SymbolKind::Class),
        Just(SymbolKind::Struct),
        Just(SymbolKind::Module),
        Just(SymbolKind::Function),
        Just(SymbolKind::Method),
        Just(SymbolKind::Const),
    ];
    let names = prop_oneof![Just("a"), Just("b"), Just("c"), Just("ab")];
    let containers = proptest::option::of(prop_oneof![Just("a"), Just("b"), Just("c")]);
    proptest::collection::vec((names, kinds, containers), 0..40).prop_map(|items| {
        items
            .into_iter()
            .enumerate()
            .map(|(index, (name, kind, container))| sym(name, kind, index + 1, container))
            .collect()
    })
}

proptest! {
    #[test]
    fn unfiltered_rows_list_every_symbol_once_under_its_parent(symbols in arb_symbols()) {
        let rows = build_outline_rows(&symbols, "");
        let mut seen: Vec<usize> = rows.iter().map(|row| row.symbol).collect();
        seen.sort_unstable();
        prop_assert_eq!(seen, (0..symbols.len()).collect::<Vec<_>>());
        // Every row is a root or one level below the nearest shallower row before it.
        let mut previous_depth = None;
        for row in &rows {
            match previous_depth {
                None => prop_assert_eq!(row.depth, 0),
                Some(depth) => prop_assert!(row.depth <= depth + 1),
            }
            previous_depth = Some(row.depth);
        }
    }

    #[test]
    fn filtered_rows_are_a_subsequence_containing_every_match(
        symbols in arb_symbols(),
        filter in prop_oneof![Just("a"), Just("b"), Just("ab"), Just("x")],
    ) {
        let all = build_outline_rows(&symbols, "");
        let filtered = build_outline_rows(&symbols, filter);
        let mut all_iter = all.iter();
        for row in &filtered {
            prop_assert!(all_iter.any(|candidate| candidate == row));
        }
        for (index, symbol) in symbols.iter().enumerate() {
            if symbol.name.contains(filter) {
                prop_assert!(filtered.iter().any(|row| row.symbol == index));
            }
        }
    }
}
