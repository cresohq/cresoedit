use super::{
    AddedPlacement, BlockLayout, LineDiff, SpacerRows, expand_tabs, line_diff, prompt_rows,
};

fn lines(added: &[&str]) -> Vec<String> {
    added.iter().map(|line| (*line).to_owned()).collect()
}

#[test]
fn unchanged_lines_at_both_ends_are_left_out() {
    let diff = line_diff("a\nb\nc\nd", "a\nB\nB2\nd");
    assert_eq!(diff.head, 1);
    assert_eq!(diff.removed, 1..3);
    assert_eq!(diff.added, lines(&["B", "B2"]));
}

#[test]
fn pure_insertions_and_deletions() {
    let inserted = line_diff("a\nb", "a\nx\nb");
    assert_eq!((inserted.head, inserted.removed.clone()), (1, 1..1));
    assert_eq!(inserted.added, lines(&["x"]));
    let deleted = line_diff("a\nx\nb", "a\nb");
    assert_eq!((deleted.removed.clone(), deleted.added.len()), (1..2, 0));
    assert!(line_diff("same\r", "same").is_empty());
}

#[test]
fn repeated_lines_are_not_counted_twice() {
    let diff = line_diff("x\nx", "x");
    assert_eq!(diff.removed.len() + diff.added.len(), 1);
}

#[test]
fn added_lines_follow_the_last_removed_row() {
    let diff = line_diff("a\nb\nc", "a\nB\nc");
    let layout = BlockLayout::new(10, 3, Some(&diff));
    assert_eq!(layout.removed_rows, 11..12);
    assert_eq!(layout.added, AddedPlacement::BelowRow(11));
    assert_eq!(
        layout.spacers(),
        vec![
            SpacerRows {
                row: 10,
                rows: 3,
                above: true
            },
            SpacerRows {
                row: 11,
                rows: 1,
                above: false
            },
        ]
    );
}

#[test]
fn insertions_go_below_the_kept_lines_or_the_prompt() {
    let after_head = BlockLayout::new(4, 3, Some(&line_diff("a", "a\nb")));
    assert_eq!(after_head.added, AddedPlacement::BelowRow(4));
    let at_start = BlockLayout::new(4, 3, Some(&line_diff("", "new")));
    assert_eq!(at_start.removed_rows, 4..5);
    assert_eq!(at_start.added, AddedPlacement::BelowRow(4));
    let before_all = LineDiff {
        head: 0,
        removed: 0..0,
        added: lines(&["x", "y"]),
    };
    let layout = BlockLayout::new(4, 3, Some(&before_all));
    assert_eq!(layout.added, AddedPlacement::BelowPrompt);
    assert_eq!(
        layout.spacers(),
        vec![SpacerRows {
            row: 4,
            rows: 5,
            above: true
        }]
    );
}

#[test]
fn without_a_proposal_only_the_prompt_takes_rows() {
    let layout = BlockLayout::new(0, 3, None);
    assert!(layout.removed_rows.is_empty());
    assert_eq!(layout.spacers().len(), 1);
}

#[test]
fn the_prompt_block_fits_any_line_height() {
    assert_eq!(prompt_rows(19.5, 1.0, false), 3);
    assert_eq!(prompt_rows(19.5, 1.0, true), 4);
    assert_eq!(prompt_rows(60.0, 1.0, false), 2);
    assert_eq!(prompt_rows(10.0, 2.0, false), 12);
}

#[test]
fn tabs_expand_to_the_next_stop() {
    assert_eq!(expand_tabs("\tx", 4), "    x");
    assert_eq!(expand_tabs("ab\tc", 4), "ab  c");
    assert_eq!(expand_tabs("\t", 0), " ");
}
