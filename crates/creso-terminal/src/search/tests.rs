use proptest::prelude::*;

use super::*;
use crate::TerminalEmulator;

fn row(text: &str, soft_wrapped: bool) -> TextRow {
    TextRow {
        text: text.to_owned(),
        soft_wrapped,
        cells: CellLayout::default(),
    }
}

/// No matches, for `assert_eq!`.
const NONE: [((usize, usize), (usize, usize)); 0] = [];

fn found(rows: &[TextRow], query: &str, match_case: bool) -> Vec<((usize, usize), (usize, usize))> {
    find_matches(rows, query, match_case)
        .into_iter()
        .map(|hit| ((hit.start.row, hit.start.col), (hit.end.row, hit.end.col)))
        .collect()
}

#[test]
fn finds_every_occurrence_in_order_without_overlaps() {
    let rows = [row("aaaa", false), row("xa", false)];
    assert_eq!(
        found(&rows, "aa", true),
        [((0, 0), (0, 2)), ((0, 2), (0, 4))]
    );
    assert_eq!(found(&rows, "a", true).len(), 5);
    assert_eq!(found(&rows, "", true), NONE);
    assert_eq!(found(&rows, "missing", true), NONE);
}

#[test]
fn match_case_off_compares_in_lowercase() {
    let rows = [row("Error: ERROR error", false)];
    assert_eq!(found(&rows, "error", false).len(), 3);
    assert_eq!(found(&rows, "ERROR", false).len(), 3);
    assert_eq!(found(&rows, "error", true), [((0, 13), (0, 18))]);
    // Non-ASCII letters fold too.
    assert_eq!(found(&[row("ÄÖÜ", false)], "äöü", false).len(), 1);
}

#[test]
fn a_match_runs_across_a_soft_wrap_but_not_a_line_break() {
    let rows = [
        row("0123456789", true),
        row("abcdefghij", true),
        row("klm", false),
        row("89", false),
    ];
    assert_eq!(found(&rows, "89ab", true), [((0, 8), (1, 2))]);
    // A match that spans three rows.
    assert_eq!(found(&rows, "9abcdefghijk", true), [((0, 9), (2, 1))]);
    // `m` ends a line, `89` starts the next one: no match across the break.
    assert_eq!(found(&rows, "m89", true), NONE);
    assert_eq!(found(&rows, "89", true).len(), 2);
}

#[test]
fn wide_characters_take_one_column() {
    let rows = [row("a中文b 中", false)];
    assert_eq!(
        found(&rows, "文b", true),
        [((0, 2), (0, 4))],
        "columns count characters"
    );
    assert_eq!(
        found(&rows, "中", true),
        [((0, 1), (0, 2)), ((0, 5), (0, 6))]
    );
}

#[test]
fn columns_on_row_cover_each_row_of_a_wrapped_match() {
    let hit = TerminalMatch {
        start: TextPos::new(2, 7),
        end: TextPos::new(4, 3),
    };
    assert_eq!(hit.columns_on_row(1), None);
    assert_eq!(hit.columns_on_row(2), Some((7, usize::MAX)));
    assert_eq!(hit.columns_on_row(3), Some((0, usize::MAX)));
    assert_eq!(hit.columns_on_row(4), Some((0, 3)));
    assert_eq!(hit.columns_on_row(5), None);
}

#[test]
fn captured_text_includes_scrollback_and_wrapped_rows() {
    let mut emu = TerminalEmulator::new(3, 10, 100);
    emu.process(b"first\r\nsecond\r\nthird\r\nfourth\r\n0123456789abc");
    let text = emu.text(7);
    assert_eq!(text.revision, 7);
    assert_eq!(text.num_rows, 3);
    let lines: Vec<&str> = text.rows.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(
        lines,
        ["first", "second", "third", "fourth", "0123456789", "abc"]
    );
    assert_eq!(text.scrollback_len, 3);
    assert!(text.rows.get(4).is_some_and(|row| row.soft_wrapped));
    // The live viewport starts at row `scrollback_len`.
    assert_eq!(
        text.rows
            .get(text.scrollback_len)
            .map(|row| row.text.as_str()),
        Some("fourth")
    );

    let hits = find_matches(&text.rows, "89AB", false);
    assert_eq!(
        hits,
        [TerminalMatch {
            start: TextPos::new(4, 8),
            end: TextPos::new(5, 2),
        }]
    );
    let first = find_matches(&text.rows, "first", true);
    assert_eq!(first.first().map(|hit| hit.start), Some(TextPos::new(0, 0)));
}

#[test]
fn match_columns_count_a_wide_character_as_two_columns() {
    let mut emu = TerminalEmulator::new(3, 20, 100);
    emu.process("a中文b".as_bytes());
    let text = emu.text(1);
    assert_eq!(
        text.rows.first().map(|row| row.text.as_str()),
        Some("a中文b")
    );
    // `a` 0, `中` 1-2, `文` 3-4, `b` 5.
    let hits = find_matches(&text.rows, "文b", true);
    assert_eq!(
        hits.first().map(|hit| (hit.start, hit.end)),
        Some((TextPos::new(0, 3), TextPos::new(0, 6)))
    );
}

#[test]
fn capturing_text_keeps_the_scroll_position() {
    let mut emu = TerminalEmulator::new(2, 10, 100);
    emu.process(b"1\r\n2\r\n3\r\n4\r\n5");
    emu.set_scrollback(2);
    let text = emu.text(1);
    assert_eq!(text.rows.len(), 5);
    assert_eq!(emu.scrollback(), 2);
}

#[test]
fn reveal_keeps_a_visible_row_and_centers_others() {
    // 100 scrollback rows, 10 visible: at the live bottom rows 100..110 are visible.
    assert_eq!(scroll_offset_to_reveal(105, 100, 10, 0), 0);
    // Row 40 is centered: top row 35, so 65 rows above the bottom.
    assert_eq!(scroll_offset_to_reveal(40, 100, 10, 0), 65);
    // Already visible at that offset: nothing moves.
    assert_eq!(scroll_offset_to_reveal(36, 100, 10, 65), 65);
    // Near the top the offset stops at the oldest row.
    assert_eq!(scroll_offset_to_reveal(2, 100, 10, 0), 100);
    // Back to a live row from deep in the history.
    assert_eq!(scroll_offset_to_reveal(108, 100, 10, 80), 0);
    // An offset past the history is treated as the oldest row.
    assert_eq!(scroll_offset_to_reveal(3, 5, 10, 50), 5);
}

proptest! {
    #[test]
    fn matches_are_ordered_disjoint_and_spell_the_query(
        lines in prop::collection::vec(("[ab ]{0,12}", any::<bool>()), 0..8),
        query in "[ab]{1,3}",
    ) {
        let rows: Vec<TextRow> = lines
            .iter()
            .map(|(text, soft_wrapped)| row(text, *soft_wrapped))
            .collect();
        let hits = find_matches(&rows, &query, true);
        let mut previous_end = TextPos::new(0, 0);
        for hit in &hits {
            prop_assert!(hit.start >= previous_end);
            prop_assert!(hit.end > hit.start);
            previous_end = hit.end;
            // Collect the matched characters row by row.
            let mut text = String::new();
            for row_index in hit.start.row..=hit.end.row {
                let Some((from, to)) = hit.columns_on_row(row_index) else {
                    continue;
                };
                let chars: Vec<char> = rows
                    .get(row_index)
                    .map_or_default(|row| row.text.chars().collect());
                let to = to.min(chars.len());
                text.extend(chars.get(from..to).unwrap_or_default());
            }
            prop_assert_eq!(&text, &query);
        }
    }
}
