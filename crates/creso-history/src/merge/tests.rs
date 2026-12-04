use proptest::prelude::*;

use super::{MergeConflict, line_stats, merge3};

fn text(lines: &[String]) -> String {
    lines.concat()
}

#[test]
fn keeps_both_sides_of_disjoint_edits() {
    let base = "a\nb\nc\nd\ne\n";
    let ours = "a\nB\nc\nd\ne\n";
    let theirs = "a\nb\nc\nD\ne\n";
    assert_eq!(
        merge3(base, ours, theirs),
        Ok(String::from("a\nB\nc\nD\ne\n"))
    );
}

#[test]
fn accepts_adjacent_line_edits() {
    let base = "a\nb\nc\n";
    assert_eq!(
        merge3(base, "A\nb\nc\n", "a\nB\nc\n"),
        Ok(String::from("A\nB\nc\n"))
    );
}

#[test]
fn rejects_overlapping_or_ambiguous_edits() {
    let base = "a\nb\nc\n";
    assert_eq!(merge3(base, "a\nX\nc\n", "a\nY\nc\n"), Err(MergeConflict));
    // Two insertions at the same position have no defined order.
    assert_eq!(
        merge3(base, "a\nX\nb\nc\n", "a\nY\nb\nc\n"),
        Err(MergeConflict)
    );
}

#[test]
fn applies_identical_changes_once() {
    let base = "a\nb\n";
    assert_eq!(merge3(base, "a\nB\n", "a\nB\n"), Ok(String::from("a\nB\n")));
}

#[test]
fn handles_missing_trailing_newlines_and_empty_texts() {
    assert_eq!(merge3("", "x", ""), Ok(String::from("x")));
    assert_eq!(
        merge3("a\nb", "a\nb\nc", "A\nb"),
        Ok(String::from("A\nb\nc"))
    );
    assert_eq!(merge3("a\n", "", "a\n"), Ok(String::new()));
}

#[test]
fn counts_line_stats() {
    assert_eq!(line_stats("a\nb\n", "a\nb\n"), (0, 0));
    assert_eq!(line_stats("a\nb\n", "a\nc\nd\n"), (2, 1));
    assert_eq!(line_stats("", "x\n"), (1, 0));
}

/// Unique base lines with a disjoint replacement for "ours" and "theirs".
fn disjoint_edits() -> impl Strategy<Value = (Vec<String>, usize, usize, usize, usize, usize, usize)>
{
    (4usize..40).prop_flat_map(|len| {
        (
            Just(len),
            0..len,
            0usize..4,
            0usize..4,
            1usize..3,
            0usize..4,
        )
            .prop_flat_map(|(len, a_start, a_len, a_new, gap, b_len)| {
                let a_len = a_len.min(len - a_start);
                let b_start = (a_start + a_len + gap).min(len);
                let b_len = b_len.min(len - b_start);
                let base = (0..len).map(|i| format!("base {i}\n")).collect::<Vec<_>>();
                (
                    Just(base),
                    Just(a_start),
                    Just(a_len),
                    Just(a_new),
                    Just(b_start),
                    Just(b_len),
                    0usize..4,
                )
            })
    })
}

fn splice(base: &[String], start: usize, len: usize, new: &[String]) -> Vec<String> {
    let mut out = base.get(..start).unwrap_or_default().to_vec();
    out.extend_from_slice(new);
    out.extend_from_slice(base.get(start + len..).unwrap_or_default());
    out
}

proptest! {
    #[test]
    fn one_sided_changes_win(base in ".{0,60}", other in ".{0,60}") {
        prop_assert_eq!(merge3(&base, &other, &base), Ok(other.clone()));
        prop_assert_eq!(merge3(&base, &base, &other), Ok(other.clone()));
        prop_assert_eq!(merge3(&base, &other, &other), Ok(other));
    }

    #[test]
    fn disjoint_edits_merge_and_revert(
        (base, a_start, a_len, a_new, b_start, b_len, b_new) in disjoint_edits()
    ) {
        // Non-empty edits only: a no-op "edit" is not a change.
        prop_assume!(a_len + a_new > 0 && b_len + b_new > 0);
        // Pure insertions directly at the other edit's boundary are reported as conflicts.
        prop_assume!(b_start > a_start + a_len || (a_len > 0 && b_len > 0));
        let a_lines = (0..a_new).map(|i| format!("agent {i}\n")).collect::<Vec<_>>();
        let b_lines = (0..b_new).map(|i| format!("other {i}\n")).collect::<Vec<_>>();
        // Apply the later region first so the earlier region's indices stay valid.
        let both = splice(&splice(&base, b_start, b_len, &b_lines), a_start, a_len, &a_lines);
        let only_agent = splice(&base, a_start, a_len, &a_lines);
        let only_other = splice(&base, b_start, b_len, &b_lines);

        prop_assert_eq!(
            merge3(&text(&base), &text(&only_agent), &text(&only_other)),
            Ok(text(&both))
        );
        // Undo the agent's edit after another writer changed a different region.
        prop_assert_eq!(
            merge3(&text(&only_agent), &text(&both), &text(&base)),
            Ok(text(&only_other))
        );
    }
}
