#![expect(
    clippy::single_range_in_vec_init,
    reason = "items are ranges; a one-item list is the point"
)]

use creso_extension_api::language::decorations::{GutterMark, Highlight, InlineHint};
use proptest::prelude::*;

use super::*;

fn highlights(id: &str, ranges: &[Range<usize>]) -> DecorationSet {
    DecorationSet {
        id: id.into(),
        title: None,
        command: None,
        items: DecorationItems::Background(
            ranges
                .iter()
                .map(|range| Highlight {
                    range: range.clone(),
                    tone: Tone::Info,
                })
                .collect(),
        ),
    }
}

fn hints(id: &str, offsets: &[usize]) -> DecorationSet {
    DecorationSet {
        id: id.into(),
        title: Some("Types".into()),
        command: Some("show".into()),
        items: DecorationItems::InlineHint(
            offsets
                .iter()
                .map(|offset| InlineHint {
                    offset: *offset,
                    text: ": u8".into(),
                    side: HintSide::After,
                    tone: Tone::Muted,
                    tooltip: None,
                    id: Some(format!("h{offset}")),
                })
                .collect(),
        ),
    }
}

fn gutter(id: &str, lines: &[usize]) -> DecorationSet {
    DecorationSet {
        id: id.into(),
        title: None,
        command: None,
        items: DecorationItems::Gutter(
            lines
                .iter()
                .map(|line| GutterMark {
                    line: *line,
                    icon: GutterIcon::Flag,
                    tone: Tone::Warning,
                    tooltip: Some("TODO".into()),
                    id: None,
                })
                .collect(),
        ),
    }
}

fn ranges(set: &StoredSet) -> Vec<Range<usize>> {
    set.items().iter().map(|item| item.range.clone()).collect()
}

#[test]
fn a_published_set_replaces_its_namesake_and_an_empty_one_removes_it() {
    let text = Rope::from("one two three\nfour");
    let mut decorations = DocumentDecorations::default();
    assert!(decorations.accept(
        vec![highlights("a", &[4..7]), hints("b", &[3])],
        &text,
        |_| false
    ));
    assert_eq!(decorations.sets().len(), 2);
    let version = decorations.version();
    assert!(decorations.accept(vec![highlights("a", &[0..3, 8..13])], &text, |_| false));
    assert!(decorations.version() > version);
    let first = decorations.sets().first().map(ranges);
    assert_eq!(first, Some(vec![0..3, 8..13]));
    assert!(decorations.accept(vec![highlights("b", &[])], &text, |_| false));
    assert_eq!(decorations.sets().len(), 1);
    assert!(!decorations.accept(vec![highlights("missing", &[])], &text, |_| false));
}

#[test]
fn hidden_sets_are_dropped_and_more_than_eight_sets_are_rejected() {
    let text = Rope::from("abc");
    let mut decorations = DocumentDecorations::default();
    assert!(!decorations.accept(vec![highlights("off", &[0..1])], &text, |id| id == "off"));
    let sets: Vec<_> = (0..8)
        .map(|index| highlights(&format!("s{index}"), &[0..1]))
        .collect();
    assert!(decorations.accept(sets, &text, |_| false));
    assert!(!decorations.accept(vec![highlights("ninth", &[0..1])], &text, |_| false));
    assert_eq!(decorations.sets().len(), 8);
}

#[test]
fn gutter_marks_sit_at_their_line_start_and_follow_edits() {
    let text = Rope::from("a\nbb\nccc");
    let mut decorations = DocumentDecorations::default();
    assert!(decorations.accept(vec![gutter("g", &[1, 2])], &text, |_| false));
    let set = decorations.sets().first().map(ranges);
    assert_eq!(set, Some(vec![2..2, 5..5]));
    // A line inserted above moves both marks down by its length.
    decorations.edit(&(0..0), 4);
    assert_eq!(
        decorations.sets().first().map(ranges),
        Some(vec![6..6, 9..9])
    );
}

#[test]
fn edits_move_ranges_drop_deleted_ones_and_hints_inside_replacements() {
    let text = Rope::from("0123456789");
    let mut decorations = DocumentDecorations::default();
    assert!(decorations.accept(
        vec![highlights("h", &[1..3, 6..8]), hints("t", &[2, 5, 9])],
        &text,
        |_| false
    ));
    // Replace 4..7 with one byte: the hint at 5 is inside and disappears, 6..8 keeps the part
    // after the edit.
    decorations.edit(&(4..7), 1);
    let sets: Vec<_> = decorations.sets().iter().map(ranges).collect();
    assert_eq!(sets, vec![vec![1..3, 4..6], vec![2..2, 7..7]]);
    // Deleting all of 1..3 removes that highlight and the hint inside it.
    decorations.edit(&(1..3), 0);
    let sets: Vec<_> = decorations.sets().iter().map(ranges).collect();
    assert_eq!(sets, vec![vec![2..4], vec![5..5]]);
}

#[test]
fn items_are_found_by_serial_for_clicks() {
    let text = Rope::from("0123456789");
    let mut decorations = DocumentDecorations::default();
    assert!(decorations.accept(vec![hints("t", &[4])], &text, |_| false));
    let serial = decorations
        .within(DecorationKind::InlineHint, 0..10)
        .map(|(_, item)| item.serial)
        .next();
    let found = serial.and_then(|serial| decorations.item(serial));
    assert!(found.is_some_and(|(set, item)| {
        set.command.as_deref() == Some("show")
            && matches!(&item.data, ItemData::Hint(hint) if hint.id.as_deref() == Some("h4"))
    }));
}

#[test]
fn checks_lines_and_character_boundaries_against_the_text() {
    let text = Rope::from("é\nb");
    assert_eq!(check_decorations(&[gutter("g", &[1])], &text), Ok(()));
    assert!(check_decorations(&[gutter("g", &[2])], &text).is_err());
    assert!(check_decorations(&[highlights("h", &[1..2])], &text).is_err());
    assert_eq!(check_decorations(&[hints("t", &[2])], &text), Ok(()));
    assert!(check_decorations(&[hints("t", &[1])], &text).is_err());
}

proptest! {
    #[test]
    fn interval_queries_match_a_linear_scan(
        spans in proptest::collection::vec((0usize..200, 1usize..40), 0..80),
        query in (0usize..240, 0usize..60),
        edit in (0usize..200, 0usize..30, 0usize..30),
    ) {
        let text = Rope::from("x".repeat(260).as_str());
        let mut ranges: Vec<Range<usize>> = spans.iter().map(|(start, len)| *start..start + len).collect();
        let mut decorations = DocumentDecorations::default();
        prop_assert!(decorations.accept(vec![highlights("h", &ranges)], &text, |_| false) || ranges.is_empty());
        let (edit_start, removed, inserted) = edit;
        let edit_range = edit_start..edit_start + removed;
        decorations.edit(&edit_range, inserted);
        ranges = ranges
            .into_iter()
            .filter_map(|range| {
                let start = shift_start(range.start, &edit_range, inserted);
                let end = shift_end(range.end, &edit_range, inserted).max(start);
                (start < end).then_some(start..end)
            })
            .collect();
        ranges.sort_by_key(|range| range.start);
        let window = query.0..query.0 + query.1;
        let mut expected: Vec<_> = ranges
            .iter()
            .filter(|range| range.end > window.start && range.start < window.end)
            .cloned()
            .collect();
        let mut found: Vec<_> = decorations
            .within(DecorationKind::Background, window)
            .map(|(_, item)| item.range.clone())
            .collect();
        expected.sort_by_key(|range| (range.start, range.end));
        found.sort_by_key(|range| (range.start, range.end));
        prop_assert_eq!(found, expected);
    }
}
