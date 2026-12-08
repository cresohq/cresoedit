use creso_terminal::{TerminalMatch, TextPos};

use super::{FindMatches, RowHit};

/// No hits, for `assert_eq!`.
const NO_HITS: [RowHit; 0] = [];

fn hit(start: (usize, usize), end: (usize, usize)) -> TerminalMatch {
    TerminalMatch {
        start: TextPos::new(start.0, start.1),
        end: TextPos::new(end.0, end.1),
    }
}

/// Matches on rows 2, 5 (two), and one wrapped from 8 to 9.
fn sample() -> Vec<TerminalMatch> {
    vec![
        hit((2, 0), (2, 3)),
        hit((5, 1), (5, 4)),
        hit((5, 6), (5, 9)),
        hit((8, 7), (9, 2)),
    ]
}

fn current_start(matches: &FindMatches) -> Option<(usize, usize)> {
    matches
        .current_match()
        .map(|hit| (hit.start.row, hit.start.col))
}

#[test]
fn a_new_query_starts_at_the_last_match_above_the_viewport_bottom() {
    let mut matches = FindMatches::default();
    matches.replace(1, 10, sample(), Some(6));
    assert_eq!(current_start(&matches), Some((5, 6)));
    assert_eq!(matches.label(false), "3 of 4");

    // At the live bottom every match is above: the most recent one.
    matches.replace(1, 10, sample(), Some(100));
    assert_eq!(current_start(&matches), Some((8, 7)));

    // Nothing above the viewport: the first match below it.
    matches.replace(1, 10, sample(), Some(1));
    assert_eq!(current_start(&matches), Some((2, 0)));
}

#[test]
fn a_refresh_keeps_the_current_match_or_moves_to_the_next() {
    let mut matches = FindMatches::default();
    matches.replace(1, 10, sample(), Some(5));
    assert_eq!(current_start(&matches), Some((5, 6)));

    // New output added a match at the end: the current one stays.
    let mut more = sample();
    more.push(hit((12, 0), (12, 3)));
    matches.replace(1, 11, more, None);
    assert_eq!(current_start(&matches), Some((5, 6)));
    assert_eq!(matches.label(false), "3 of 5");

    // The current match is gone: the next one after it.
    matches.replace(1, 12, vec![hit((2, 0), (2, 3)), hit((7, 0), (7, 3))], None);
    assert_eq!(current_start(&matches), Some((7, 0)));

    // Nothing after it: the last one.
    matches.replace(1, 13, vec![hit((2, 0), (2, 3))], None);
    assert_eq!(current_start(&matches), Some((2, 0)));

    // Another tab: no previous match to keep, so the most recent one.
    matches.replace(2, 1, sample(), None);
    assert_eq!(current_start(&matches), Some((8, 7)));
    assert!(matches.is_for_tab(2));
    assert!(matches.is_current(2, 1));
    assert!(!matches.is_current(1, 1));
}

#[test]
fn stepping_wraps_in_both_directions() {
    let mut matches = FindMatches::default();
    matches.replace(1, 1, sample(), Some(100));
    let step = |matches: &mut FindMatches, forward| {
        matches
            .step(forward)
            .map(|hit| (hit.start.row, hit.start.col))
    };
    assert_eq!(step(&mut matches, true), Some((2, 0)));
    assert_eq!(step(&mut matches, false), Some((8, 7)));
    assert_eq!(step(&mut matches, false), Some((5, 6)));

    let mut empty = FindMatches::default();
    empty.replace(1, 1, Vec::new(), Some(0));
    assert_eq!(step(&mut empty, true), None);
}

#[test]
fn labels_cover_empty_queries_and_missing_results() {
    let mut matches = FindMatches::default();
    assert_eq!(matches.label(false), "");
    matches.replace(1, 1, Vec::new(), Some(0));
    assert_eq!(matches.label(false), "No results");
    assert_eq!(matches.label(true), "");
    assert!(!matches.has_matches());
    matches.clear();
    assert_eq!(matches.label(false), "");
}

#[test]
fn row_hits_include_wrapped_parts_and_mark_the_current_match() {
    let mut matches = FindMatches::default();
    matches.replace(1, 1, sample(), Some(5));
    assert_eq!(matches.hits_on_row(0), NO_HITS);
    assert_eq!(matches.hits_on_row(2), [(0, 3, false)]);
    assert_eq!(matches.hits_on_row(5), [(1, 4, false), (6, 9, true)]);
    assert_eq!(matches.hits_on_row(8), [(7, usize::MAX, false)]);
    assert_eq!(matches.hits_on_row(9), [(0, 2, false)]);
    assert_eq!(matches.hits_on_row(10), NO_HITS);
}
