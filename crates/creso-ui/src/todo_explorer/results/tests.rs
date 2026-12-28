use std::path::PathBuf;
use std::sync::Arc;

use creso_projects::{MarkerHit, MarkerQuery, MarkerSearchSummary, MarkerSet};

use super::{MARKER_LIST_LIMIT, MAX_MARKERS, MarkerResults};

fn hit(path: &str, line: usize, marker: &str) -> MarkerHit {
    MarkerHit {
        full_path: PathBuf::from("/p").join(path),
        relative_path: path.to_owned(),
        line_number: line,
        column: 1,
        marker: Arc::from(marker),
        message: format!("{path} {line}"),
    }
}

fn markers() -> MarkerSet {
    MarkerSet::new(&["TODO", "FIXME", "HACK"])
}

#[test]
fn batches_from_parallel_workers_end_up_sorted_by_path_and_line() {
    let mut results = MarkerResults::default();
    results.append(vec![hit("src/b.rs", 4, "TODO"), hit("src/b.rs", 9, "TODO")]);
    results.append(vec![hit("src/a.rs", 2, "FIXME")]);
    results.append(vec![hit("src/c.rs", 1, "HACK")]);
    let query = MarkerQuery::parse("", &markers());
    let order: Vec<(&str, usize)> = results
        .matches(&query)
        .shown
        .into_iter()
        .map(|hit| (hit.relative_path.as_str(), hit.line_number))
        .collect();
    assert_eq!(
        order,
        vec![
            ("src/a.rs", 2),
            ("src/b.rs", 4),
            ("src/b.rs", 9),
            ("src/c.rs", 1)
        ]
    );
}

#[test]
fn matches_filter_and_cap_the_list() {
    let mut results = MarkerResults::default();
    results.append(
        (1..=MARKER_LIST_LIMIT + 5)
            .map(|line| hit("a.rs", line, if line % 2 == 0 { "TODO" } else { "FIXME" }))
            .collect(),
    );
    let all = results.matches(&MarkerQuery::parse("", &markers()));
    assert_eq!(all.shown.len(), MARKER_LIST_LIMIT);
    assert_eq!(all.total, MARKER_LIST_LIMIT + 5);
    let todos = results.matches(&MarkerQuery::parse("todo", &markers()));
    assert!(todos.shown.iter().all(|hit| hit.marker.as_ref() == "TODO"));
}

#[test]
fn notes_tell_an_unfinished_search_from_no_matches() {
    let mut results = MarkerResults::default();
    assert_eq!(
        results.empty_note(&markers()),
        "Searching the project for TODO, FIXME, or HACK…"
    );
    results.finish(&MarkerSearchSummary::default());
    assert_eq!(
        results.empty_note(&markers()),
        "No TODO, FIXME, or HACK markers in this project."
    );
    assert_eq!(
        results.empty_note(&MarkerSet::new(&["NOTE"])),
        "No NOTE markers in this project."
    );

    let mut results = MarkerResults::default();
    results.append(vec![hit("a.rs", 1, "TODO")]);
    assert_eq!(
        results.footer_note(1, 1).as_deref(),
        Some("Still searching…")
    );
    results.finish(&MarkerSearchSummary::default());
    assert_eq!(results.footer_note(1, 1), None);
    assert_eq!(
        results.empty_note(&markers()),
        "No markers match this filter."
    );
    assert!(results.is_finished());
}

#[test]
fn the_list_stops_at_the_marker_limit() {
    let mut results = MarkerResults::default();
    results.append(
        (1..=MAX_MARKERS + 3)
            .map(|line| hit("a.rs", line, "TODO"))
            .collect(),
    );
    results.finish(&MarkerSearchSummary::default());
    assert_eq!(results.len(), MAX_MARKERS);
    let note = results.footer_note(MARKER_LIST_LIMIT, MAX_MARKERS);
    assert!(note.is_some_and(|note| note.contains("Only the first")));
}

#[test]
fn notes_say_when_files_could_not_be_read() {
    let summary = MarkerSearchSummary {
        unreadable: 2,
        ..MarkerSearchSummary::default()
    };
    let gaps = "2 files or folders could not be read.";
    let mut results = MarkerResults::default();
    results.finish(&summary);
    let empty = results.empty_note(&markers());
    assert!(
        empty.starts_with("No TODO") && empty.ends_with(gaps),
        "{empty}"
    );
    results.append(vec![hit("a.rs", 1, "TODO")]);
    assert_eq!(results.footer_note(1, 1).as_deref(), Some(gaps));
}
