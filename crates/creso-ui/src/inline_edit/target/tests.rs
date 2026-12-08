use creso_core::Rope;
use proptest::prelude::*;

use super::{BufferEdit, EditTarget, still_matches};

const TEXT: &str = "fn a() {\n    one();\n    two();\n}\n";

fn target(text: &str, selection: std::ops::Range<usize>) -> (Rope, EditTarget) {
    let rope = Rope::from_str(text);
    let target = EditTarget::from_selection(&rope, selection);
    (rope, target)
}

#[test]
fn an_empty_selection_targets_its_whole_line() {
    let cursor = TEXT.find("one").unwrap_or_default();
    let (rope, target) = target(TEXT, cursor..cursor);
    assert_eq!(target.range, 9..19);
    assert_eq!(target.lines, 9..19);
    assert_eq!(target.first_row(&rope), 1);
    assert_eq!(target.last_row(&rope), 1);
}

#[test]
fn a_partial_selection_keeps_its_range_and_shows_whole_lines() {
    let start = TEXT.find("one").unwrap_or_default();
    let end = TEXT.find("two").unwrap_or_default();
    let (rope, target) = target(TEXT, end..start);
    assert_eq!(target.range, start..end);
    assert_eq!(target.lines, 9..30);
    let read = target.read(&rope);
    assert_eq!(
        read.as_ref().map(|t| t.selection.as_str()),
        Some("one();\n    ")
    );
    assert_eq!(
        read.as_ref().map(|t| t.before.as_str()),
        Some("fn a() {\n    ")
    );
    assert_eq!(read.as_ref().map(|t| t.after.as_str()), Some("two();\n}\n"));
}

#[test]
fn a_selection_up_to_the_next_line_start_leaves_that_line_out() {
    let start = TEXT.find("    one").unwrap_or_default();
    let end = TEXT.find("    two").unwrap_or_default();
    let (rope, target) = target(TEXT, start..end);
    assert_eq!(target.range, 9..19);
    assert_eq!(target.lines, 9..19);
    assert_eq!(target.last_row(&rope), 1);
}

#[test]
fn crlf_line_breaks_stay_outside_the_target() {
    let text = "a\r\nbb\r\nc";
    let (_, target) = target(text, 3..7);
    assert_eq!(target.range, 3..5);
    assert_eq!(target.lines, 3..5);
}

#[test]
fn context_is_limited_to_the_lines_around_the_selection() {
    let text: String = (0..200)
        .flat_map(|i| ["line ".to_owned(), i.to_string(), "\n".to_owned()])
        .collect();
    let start = text.find("line 100\n").unwrap_or_default();
    let (rope, target) = target(&text, start..start);
    let read = target.read(&rope);
    let before = read.as_ref().map_or_default(|t| t.before.clone());
    let after = read.map_or_default(|t| t.after);
    assert!(before.starts_with("line 40\n"));
    assert!(before.ends_with("line 99\n"));
    assert!(after.starts_with("\nline 101"));
    assert!(after.ends_with("line 160"));
}

#[test]
fn edits_before_the_lines_move_them_and_edits_after_change_nothing() {
    let (_, mut target) = target(TEXT, 9..9);
    assert!(!target.follow(BufferEdit {
        start: 0,
        old_end: 2,
        new_end: 5,
    }));
    assert_eq!(target.lines, 12..22);
    assert!(!target.follow(BufferEdit {
        start: 30,
        old_end: 31,
        new_end: 30,
    }));
    assert_eq!(target.range, 12..22);
}

#[test]
fn edits_on_the_lines_or_their_line_breaks_touch_them() {
    for (start, old_end, new_end) in [(9, 9, 10), (19, 19, 20), (8, 9, 8), (12, 14, 12)] {
        let (_, mut target) = target(TEXT, 9..9);
        assert!(target.follow(BufferEdit {
            start,
            old_end,
            new_end,
        }));
    }
}

#[test]
fn the_snapshot_check_notices_changed_text() {
    let (rope, target) = target(TEXT, 9..9);
    let snapshot = target.read(&rope);
    assert!(
        snapshot
            .as_ref()
            .is_some_and(|s| still_matches(&rope, &target, s))
    );
    let changed = Rope::from_str("fn a() {\n    uno();\n    two();\n}\n");
    assert!(snapshot.is_some_and(|s| !still_matches(&changed, &target, &s)));
}

proptest! {
    #[test]
    fn untouched_targets_keep_their_text(
        prefix in "[a-z\n]{0,20}",
        middle in "[a-z]{1,8}",
        inserted in "[a-z\n]{0,6}",
        at in 0usize..20,
    ) {
        let text = format!("{prefix}\n{middle}\nend");
        let line_start = prefix.len() + 1;
        let rope = Rope::from_str(&text);
        let mut target = EditTarget::from_selection(&rope, line_start..line_start);
        let snapshot = target.read(&rope);
        let at = at.min(prefix.len());
        let edited = format!("{}{inserted}{}", prefix.get(..at).unwrap_or_default(), text.get(at..).unwrap_or_default());
        let touched = target.follow(BufferEdit { start: at, old_end: at, new_end: at + inserted.len() });
        prop_assert!(!touched || at == prefix.len());
        if !touched {
            let rope = Rope::from_str(&edited);
            prop_assert!(snapshot.is_some_and(|s| still_matches(&rope, &target, &s)));
        }
    }
}

#[test]
fn a_target_past_the_end_of_the_text_reads_nothing() {
    let (_, target) = target(TEXT, 9..19);
    let short = Rope::from_str("fn a() {\n");
    assert!(target.read(&short).is_none());
    let multibyte = Rope::from_str("fn a() {\n    ä");
    let inside_a_char = EditTarget {
        range: 9..14,
        lines: 9..15,
    };
    assert!(inside_a_char.read(&multibyte).is_none());
}
