use std::sync::Arc;

use creso_core::Rope;
use proptest::prelude::*;

use super::{
    LineRuns, LineSplice, MAX_COLUMNS, Run, SETTLE_LINES, changed_lines, chunk_runs, settled_len,
    splice_lines,
};

const FG: [u8; 4] = [200, 200, 200, 255];
const KW: [u8; 4] = [255, 0, 0, 255];
const STR: [u8; 4] = [0, 255, 0, 255];

fn run(start: u16, end: u16, color: [u8; 4]) -> Run {
    Run { start, end, color }
}

#[test]
fn splits_runs_at_whitespace_and_color_changes() {
    // "let x = \"a\";" with `let` as keyword and the string literal colored.
    let text = "let x = \"a\";";
    let styles = vec![(0..3, Some(KW)), (8..11, Some(STR))];
    let lines = chunk_runs(text, 0, 1, &styles, FG, 4);
    let expected: LineRuns = Arc::from([
        run(0, 3, KW),
        run(4, 5, FG),
        run(6, 7, FG),
        run(8, 11, STR),
        run(11, 12, FG),
    ]);
    assert_eq!(lines, vec![expected]);
}

#[test]
fn styles_are_matched_across_lines_with_absolute_offsets() {
    // The chunk starts at byte 4 of the text, so `cd` on its second line is bytes 9..11.
    let chunk = "ab\n  cd\r\n\nlast";
    let styles = vec![(4..5, Some(KW)), (9..11, Some(STR))];
    let lines = chunk_runs(chunk, 4, 4, &styles, FG, 4);
    let expected: Vec<Vec<Run>> = vec![
        vec![run(0, 1, KW), run(1, 2, FG)],
        vec![run(2, 4, STR)],
        vec![],
        vec![run(0, 4, FG)],
    ];
    assert_eq!(plain(&lines), expected);
}

#[test]
fn tabs_advance_to_the_next_tab_stop() {
    let lines = chunk_runs("\tx\ty", 0, 1, &[], FG, 4);
    assert_eq!(plain(&lines), vec![vec![run(4, 5, FG), run(8, 9, FG)]]);
}

#[test]
fn long_lines_are_clipped_and_missing_lines_padded() {
    let long = "x".repeat(usize::from(MAX_COLUMNS) + 50);
    let lines = chunk_runs(&long, 0, 2, &[], FG, 4);
    assert_eq!(plain(&lines), vec![vec![run(0, MAX_COLUMNS, FG)], vec![]]);
}

#[test]
fn changed_lines_keeps_common_prefix_and_suffix() {
    let old = Rope::from_str("a\nb\nc\nd\n");
    let new = Rope::from_str("a\nB\nB2\nc\nd\n");
    assert_eq!(
        changed_lines(&old, &new),
        Some(LineSplice {
            start: 1,
            old_end: 2,
            new_end: 3
        })
    );
    assert_eq!(changed_lines(&old, &old.clone()), None);
}

#[test]
fn changed_lines_handles_appends_and_deletions_at_the_ends() {
    let old = Rope::from_str("a\nb");
    // The trailing newline adds an empty third line; the first two stay.
    let appended = Rope::from_str("a\nb\n");
    assert_eq!(
        changed_lines(&old, &appended),
        Some(LineSplice {
            start: 2,
            old_end: 2,
            new_end: 3
        })
    );
    let emptied = Rope::from_str("");
    assert_eq!(
        changed_lines(&old, &emptied),
        Some(LineSplice {
            start: 0,
            old_end: 2,
            new_end: 1
        })
    );
}

#[test]
fn restyling_stops_once_colors_match_again() {
    let a = line_of("a");
    let b = line_of("bb");
    let mut before = vec![LineRuns::default(); SETTLE_LINES];
    let mut after = before.clone();
    assert_eq!(settled_len(&before, &after, false), None);
    before.push(a.clone());
    after.push(b.clone());
    for (old, new) in [(&before, &after), (&after, &before)] {
        assert_eq!(settled_len(old, new, true), Some(new.len()));
    }
    let old = vec![a.clone(); 6];
    // Two recolored lines, then the old colors return.
    let mut new = vec![b.clone(), b.clone()];
    new.extend(std::iter::repeat_n(a.clone(), SETTLE_LINES + 1));
    assert_eq!(settled_len(&old, &new, false), Some(2));
    // Still different at the end of the chunk: keep going, unless the file ends here.
    let differing = vec![b, a];
    assert_eq!(settled_len(&old, &differing, false), None);
    assert_eq!(settled_len(&old, &differing, true), Some(1));
    assert_eq!(settled_len(&old, &[], true), Some(0));
}

fn plain(lines: &[LineRuns]) -> Vec<Vec<Run>> {
    lines.iter().map(|line| line.to_vec()).collect()
}

fn line_of(text: &str) -> LineRuns {
    chunk_runs(text, 0, 1, &[], FG, 4)
        .pop()
        .unwrap_or_else(|| Arc::from([]))
}

fn all_lines(text: &str) -> Vec<LineRuns> {
    let count = text.split('\n').count();
    chunk_runs(text, 0, count, &[], FG, 4)
}

proptest! {
    /// Splicing the changed lines into the old picture gives the picture of the new text.
    #[test]
    fn incremental_update_matches_a_full_rebuild(
        old in proptest::collection::vec("[ab ]{0,3}", 1..8),
        new in proptest::collection::vec("[ab ]{0,3}", 1..8),
    ) {
        let old_text = old.join("\n");
        let new_text = new.join("\n");
        let mut lines = all_lines(&old_text);
        let new_lines: Vec<&str> = new_text.split('\n').collect();
        if let Some(splice) = changed_lines(&Rope::from_str(&old_text), &Rope::from_str(&new_text)) {
            let replacement = new_lines
                .get(splice.start..splice.new_end)
                .unwrap_or_default()
                .iter()
                .map(|line| line_of(line))
                .collect();
            splice_lines(&mut lines, splice, replacement);
        }
        prop_assert_eq!(lines, all_lines(&new_text));
    }
}
