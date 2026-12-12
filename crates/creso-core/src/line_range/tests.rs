use std::error::Error;
use std::fmt::Write as _;

use proptest::prelude::*;
use ropey::Rope;

use super::{
    LineRangeEdit, cut_line_in_rope, duplicate_lines_in_rope, move_lines_in_rope,
    toggle_line_comment_in_rope,
};
use crate::{
    LanguageId, MoveDirection, MoveLinesResult, cut_line, duplicate_lines, move_lines,
    toggle_line_comment,
};

/// Applies `edit` to `text` and returns the new text with the selection.
fn apply(text: &str, edit: &LineRangeEdit) -> Result<MoveLinesResult, Box<dyn Error>> {
    let mut out = text.to_owned();
    if !out.is_char_boundary(edit.byte_range.start) || !out.is_char_boundary(edit.byte_range.end) {
        return Err(format!("edit range {:?} splits a char", edit.byte_range).into());
    }
    if edit.byte_range.end > out.len() {
        return Err(format!("edit range {:?} past the end", edit.byte_range).into());
    }
    out.replace_range(edit.byte_range.clone(), &edit.replacement);
    Ok(MoveLinesResult {
        text: out,
        selection_start: edit.selection_start,
        selection_end: edit.selection_end,
    })
}

/// A file far longer than any window, so a whole-document copy would show in the edit range.
fn long_text(lines: usize) -> String {
    let mut text = String::new();
    for i in 0..lines {
        let _ = writeln!(text, "line {i}");
    }
    text
}

#[test]
fn move_line_up_touches_only_the_two_lines() -> Result<(), Box<dyn Error>> {
    let text = long_text(10_000);
    let rope = Rope::from_str(&text);
    let cursor = text.find("line 5000\n").ok_or("missing line")? + 2;

    let edit = move_lines_in_rope(&rope, cursor, cursor, MoveDirection::Up).ok_or("no edit")?;

    assert!(edit.byte_range.len() <= "line 4999\nline 5000".len());
    let moved = apply(&text, &edit)?;
    let expected = move_lines(&text, cursor, cursor, MoveDirection::Up).ok_or("no edit")?;
    assert_eq!(moved, expected);
    Ok(())
}

#[test]
fn move_line_stops_at_the_document_edges() {
    let rope = Rope::from_str("first\nsecond");
    assert_eq!(move_lines_in_rope(&rope, 2, 2, MoveDirection::Up), None);
    assert_eq!(move_lines_in_rope(&rope, 8, 8, MoveDirection::Down), None);
}

#[test]
fn move_down_keeps_a_selection_that_ends_at_the_next_line() -> Result<(), Box<dyn Error>> {
    // The selection covers `b\n` and ends at column 0 of `c`, which is not moved.
    let text = "a\nb\nc\nd\ne\n";
    let rope = Rope::from_str(text);
    let edit = move_lines_in_rope(&rope, 2, 4, MoveDirection::Down).ok_or("no edit")?;
    let moved = apply(text, &edit)?;
    assert_eq!(moved.text, "a\nc\nb\nd\ne\n");
    assert_eq!((moved.selection_start, moved.selection_end), (4, 6));
    Ok(())
}

#[test]
fn duplicate_lines_keeps_a_backward_selection() -> Result<(), Box<dyn Error>> {
    let text = "keep\nalpha\nbeta\ntail";
    let rope = Rope::from_str(text);
    let (start, end) = (14, 6);

    let edit = duplicate_lines_in_rope(&rope, start, end, MoveDirection::Down).ok_or("no edit")?;

    let duplicated = apply(text, &edit)?;
    assert_eq!(
        duplicated,
        duplicate_lines(text, start, end, MoveDirection::Down)
    );
    assert!(duplicated.selection_start > duplicated.selection_end);
    Ok(())
}

#[test]
fn toggle_comment_touches_only_the_selected_lines() -> Result<(), Box<dyn Error>> {
    let text = long_text(10_000);
    let rope = Rope::from_str(&text);
    let start = text.find("line 300\n").ok_or("missing line")?;
    let end = text.find("line 302\n").ok_or("missing line")? + 3;

    let edit = toggle_line_comment_in_rope(&rope, start, end, LanguageId::Rust).ok_or("no edit")?;

    assert!(edit.byte_range.start >= start && edit.byte_range.end <= end);
    let toggled = apply(&text, &edit)?;
    let expected = toggle_line_comment(&text, start, end, LanguageId::Rust).ok_or("no edit")?;
    assert_eq!(toggled, expected);
    Ok(())
}

#[test]
fn toggle_comment_is_none_for_plain_text() {
    let rope = Rope::from_str("plain\n");
    assert_eq!(
        toggle_line_comment_in_rope(&rope, 0, 0, LanguageId::PlainText),
        None
    );
}

#[test]
fn uncommenting_keeps_the_caret_on_its_character() -> Result<(), Box<dyn Error>> {
    // The caret sits before `x` in `<!-- x -->` and stays there, on its own line.
    let text = "<p>\n\n<!-- x -->\nafter";
    let rope = Rope::from_str(text);
    let edit = toggle_line_comment_in_rope(&rope, 10, 10, LanguageId::Html).ok_or("no edit")?;
    let toggled = apply(text, &edit)?;
    assert_eq!(toggled.text, "<p>\n\nx\nafter");
    assert_eq!((toggled.selection_start, toggled.selection_end), (5, 5));
    let expected = toggle_line_comment(text, 10, 10, LanguageId::Html).ok_or("no edit")?;
    assert_eq!(toggled, expected);
    Ok(())
}

#[test]
fn cut_line_returns_the_line_and_the_caret() -> Result<(), Box<dyn Error>> {
    let text = long_text(1_000);
    let rope = Rope::from_str(&text);
    let cursor = text.find("line 500\n").ok_or("missing line")? + 4;

    let (edit, cut_text) = cut_line_in_rope(&rope, cursor).ok_or("no edit")?;

    assert_eq!(cut_text, "line 500\n");
    let expected = cut_line(&text, cursor).ok_or("no edit")?;
    let cut = apply(&text, &edit)?;
    assert_eq!(cut.text, expected.text);
    assert_eq!(
        (cut.selection_start, cut.selection_end),
        (expected.cursor, expected.cursor)
    );
    assert_eq!(cut_line_in_rope(&Rope::new(), 0), None);
    Ok(())
}

#[test]
fn no_op_edits_report_themselves() -> Result<(), Box<dyn Error>> {
    // Moving one of two identical lines changes nothing but the selection.
    let rope = Rope::from_str("same\nsame\n");
    let edit = move_lines_in_rope(&rope, 6, 6, MoveDirection::Up).ok_or("no edit")?;
    assert!(edit.is_noop());
    assert_eq!((edit.selection_start, edit.selection_end), (1, 1));
    Ok(())
}

/// Short lines from a small alphabet with comment delimiters, blank lines, `\r`, and multi-byte
/// characters, so edge cases (empty lines, delimiters, char boundaries) come up often.
fn text_strategy() -> impl Strategy<Value = String> {
    let piece = prop::sample::select(vec![
        "a", "b", " ", "\t", "\n", "\n", "\n", "//", "# ", "--", "<!--", "-->", "/*", "*/", "é",
        "🦀", "\u{3000}", "\r",
    ]);
    prop::collection::vec(piece, 0..40).prop_map(|pieces| pieces.concat())
}

fn language_strategy() -> impl Strategy<Value = LanguageId> {
    prop::sample::select(vec![
        LanguageId::Rust,
        LanguageId::Python,
        LanguageId::Sql,
        LanguageId::Css,
        LanguageId::Html,
        LanguageId::PlainText,
    ])
}

fn direction_strategy() -> impl Strategy<Value = MoveDirection> {
    prop::sample::select(vec![MoveDirection::Up, MoveDirection::Down])
}

proptest! {
    #[test]
    fn move_lines_in_rope_matches_the_whole_document(
        text in text_strategy(),
        start in 0usize..200,
        end in 0usize..200,
        direction in direction_strategy(),
    ) {
        let rope = Rope::from_str(&text);
        let edit = move_lines_in_rope(&rope, start, end, direction);
        let expected = move_lines(&text, start, end, direction);
        match (edit, expected) {
            (None, None) => {}
            (Some(edit), Some(expected)) => {
                let applied = apply(&text, &edit).map_err(|err| TestCaseError::fail(err.to_string()))?;
                prop_assert_eq!(applied, expected);
            }
            (edit, expected) => prop_assert!(false, "rope {edit:?} vs text {expected:?}"),
        }
    }

    #[test]
    fn duplicate_lines_in_rope_matches_the_whole_document(
        text in text_strategy(),
        start in 0usize..200,
        end in 0usize..200,
        direction in direction_strategy(),
    ) {
        let rope = Rope::from_str(&text);
        let edit = duplicate_lines_in_rope(&rope, start, end, direction)
            .ok_or_else(|| TestCaseError::fail("no edit"))?;
        let applied = apply(&text, &edit).map_err(|err| TestCaseError::fail(err.to_string()))?;
        prop_assert_eq!(applied, duplicate_lines(&text, start, end, direction));
    }

    #[test]
    fn toggle_line_comment_in_rope_matches_the_whole_document(
        text in text_strategy(),
        start in 0usize..200,
        end in 0usize..200,
        language in language_strategy(),
    ) {
        let rope = Rope::from_str(&text);
        let edit = toggle_line_comment_in_rope(&rope, start, end, language);
        let expected = toggle_line_comment(&text, start, end, language);
        match (edit, expected) {
            (None, None) => {}
            (Some(edit), Some(expected)) => {
                let applied = apply(&text, &edit).map_err(|err| TestCaseError::fail(err.to_string()))?;
                prop_assert_eq!(applied, expected);
            }
            (edit, expected) => prop_assert!(false, "rope {edit:?} vs text {expected:?}"),
        }
    }

    #[test]
    fn cut_line_in_rope_matches_the_whole_document(
        text in text_strategy(),
        cursor in 0usize..200,
    ) {
        let rope = Rope::from_str(&text);
        let edit = cut_line_in_rope(&rope, cursor);
        let expected = cut_line(&text, cursor);
        match (edit, expected) {
            (None, None) => {}
            (Some((edit, cut_text)), Some(expected)) => {
                let applied = apply(&text, &edit).map_err(|err| TestCaseError::fail(err.to_string()))?;
                prop_assert_eq!(applied.text, expected.text);
                prop_assert_eq!(applied.selection_start, expected.cursor);
                prop_assert_eq!(applied.selection_end, expected.cursor);
                prop_assert_eq!(cut_text, expected.cut_text);
            }
            (edit, expected) => prop_assert!(false, "rope {edit:?} vs text {expected:?}"),
        }
    }
}
