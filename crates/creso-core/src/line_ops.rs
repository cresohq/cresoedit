//! Pure Rust line-level editing operations (Move, Duplicate, and Cut Line).

use std::ops::Range;

/// Minimal UTF-8 / UTF-16 edit transforming an old string into a new string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    /// UTF-8 byte range in the original text to replace.
    pub byte_range: Range<usize>,
    /// UTF-16 code-unit range in the original text matching `byte_range`.
    pub utf16_range: Range<usize>,
    /// Replacement UTF-8 text inserted over `byte_range`.
    pub replacement: String,
}

/// Computes the minimal contiguous edit transforming `old` into `new`.
///
/// Returns `None` when `old == new`. Both `byte_range` and `utf16_range` always fall on valid
/// Unicode scalar boundaries.
pub fn compute_minimal_edit(old: &str, new: &str) -> Option<TextEdit> {
    if old == new {
        return None;
    }

    let mut prefix_bytes = 0usize;
    for (old_ch, new_ch) in old.chars().zip(new.chars()) {
        if old_ch == new_ch {
            prefix_bytes += old_ch.len_utf8();
        } else {
            break;
        }
    }

    let old_rem = old.get(prefix_bytes..)?;
    let new_rem = new.get(prefix_bytes..)?;

    let mut suffix_bytes = 0usize;
    for (old_ch, new_ch) in old_rem.chars().rev().zip(new_rem.chars().rev()) {
        if old_ch == new_ch {
            suffix_bytes += old_ch.len_utf8();
        } else {
            break;
        }
    }

    let byte_start = prefix_bytes;
    let byte_end = old.len().saturating_sub(suffix_bytes);
    let new_end = new.len().saturating_sub(suffix_bytes);
    let replacement = new.get(byte_start..new_end)?.to_owned();

    let utf16_start = old.get(..byte_start)?.encode_utf16().count();
    let utf16_len = old.get(byte_start..byte_end)?.encode_utf16().count();

    Some(TextEdit {
        byte_range: byte_start..byte_end,
        utf16_range: utf16_start..utf16_start + utf16_len,
        replacement,
    })
}

/// Direction to move or duplicate the currently selected line block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveDirection {
    /// Move or duplicate the selected line(s) upward.
    Up,
    /// Move or duplicate the selected line(s) downward.
    Down,
}

/// Updated document text and UTF-8 byte selection offsets produced by [`move_lines`] or
/// [`duplicate_lines`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveLinesResult {
    /// Updated document text.
    pub text: String,
    /// Updated selection start offset (UTF-8 byte offset).
    pub selection_start: usize,
    /// Updated selection end offset (UTF-8 byte offset).
    pub selection_end: usize,
}

/// Updated document text, copied line text, and cursor byte offset produced by [`cut_line`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutLineResult {
    /// Remaining document text after removing the active line.
    pub text: String,
    /// Line contents placed onto the clipboard (including trailing `\n`).
    pub cut_text: String,
    /// Updated caret byte offset in `text`.
    pub cursor: usize,
}

#[derive(Debug, Clone, Copy)]
struct LineSpan<'a> {
    start: usize,
    content: &'a str,
}

/// Moves the inclusive line range covered by `(selection_start, selection_end)` one line up or
/// down, returning the updated text and shifted UTF-8 byte offsets.
///
/// Returns `None` if the selected block is already at the document boundary for `direction`.
///
/// If `selection_end > selection_start` (or the reverse for backward selections) and the upper
/// selection boundary sits right at column 0 of the following line after a `\n`, that trailing
/// empty line is excluded from the moved block (matching VS Code / Zed behavior).
pub fn move_lines(
    text: &str,
    selection_start: usize,
    selection_end: usize,
    direction: MoveDirection,
) -> Option<MoveLinesResult> {
    let clamped_start = clamp_to_char_boundary(text, selection_start);
    let clamped_end = clamp_to_char_boundary(text, selection_end);
    let is_reversed = clamped_start > clamped_end;
    let (lo, hi) = if is_reversed {
        (clamped_end, clamped_start)
    } else {
        (clamped_start, clamped_end)
    };

    let lines = collect_lines(text);
    let first_line = line_of_offset(&lines, lo);
    let mut last_line = line_of_offset(&lines, hi);

    if hi > lo
        && last_line > first_line
        && lines.get(last_line).is_some_and(|line| line.start == hi)
    {
        last_line -= 1;
    }

    let (new_text, new_lo, new_hi) = match direction {
        MoveDirection::Up => {
            if first_line == 0 {
                return None;
            }
            let above_idx = first_line - 1;
            let above = lines.get(above_idx)?;
            let delta = above.content.len() + 1;

            let prefix = lines.get(..above_idx).unwrap_or(&[]);
            let block = lines.get(first_line..=last_line).unwrap_or(&[]);
            let suffix = lines.get(last_line + 1..).unwrap_or(&[]);
            let moved = join_line_groups(
                text.len(),
                &[prefix, block, std::slice::from_ref(above), suffix],
            );

            (moved, lo.saturating_sub(delta), hi.saturating_sub(delta))
        }
        MoveDirection::Down => {
            let below_idx = last_line + 1;
            if below_idx >= lines.len() {
                return None;
            }
            let below = lines.get(below_idx)?;
            let delta = below.content.len() + 1;

            let prefix = lines.get(..first_line).unwrap_or(&[]);
            let block = lines.get(first_line..=last_line).unwrap_or(&[]);
            let suffix = lines.get(below_idx + 1..).unwrap_or(&[]);
            let moved = join_line_groups(
                text.len(),
                &[prefix, std::slice::from_ref(below), block, suffix],
            );

            let max_len = moved.len();
            (moved, (lo + delta).min(max_len), (hi + delta).min(max_len))
        }
    };

    let (new_start, new_end) = if is_reversed {
        (new_hi, new_lo)
    } else {
        (new_lo, new_hi)
    };

    Some(MoveLinesResult {
        text: new_text,
        selection_start: new_start,
        selection_end: new_end,
    })
}

/// Duplicates the inclusive line range covered by `(selection_start, selection_end)` upward or
/// downward, returning the updated text and selection offsets.
///
/// - [`MoveDirection::Up`] keeps the caret/selection on the upper copy.
/// - [`MoveDirection::Down`] advances the caret/selection onto the newly inserted lower copy.
pub fn duplicate_lines(
    text: &str,
    selection_start: usize,
    selection_end: usize,
    direction: MoveDirection,
) -> MoveLinesResult {
    let clamped_start = clamp_to_char_boundary(text, selection_start);
    let clamped_end = clamp_to_char_boundary(text, selection_end);
    let is_reversed = clamped_start > clamped_end;
    let (lo, hi) = if is_reversed {
        (clamped_end, clamped_start)
    } else {
        (clamped_start, clamped_end)
    };

    let lines = collect_lines(text);
    let first_line = line_of_offset(&lines, lo);
    let mut last_line = line_of_offset(&lines, hi);

    if hi > lo
        && last_line > first_line
        && lines.get(last_line).is_some_and(|line| line.start == hi)
    {
        last_line -= 1;
    }

    let prefix = lines.get(..first_line).unwrap_or(&[]);
    let block = lines.get(first_line..=last_line).unwrap_or(&[]);
    let suffix = lines.get(last_line + 1..).unwrap_or(&[]);
    let delta: usize = block.iter().map(|line| line.content.len() + 1).sum();

    let new_text = join_line_groups(text.len() + delta, &[prefix, block, block, suffix]);
    let (new_lo, new_hi) = match direction {
        MoveDirection::Up => (lo, hi),
        MoveDirection::Down => (
            (lo + delta).min(new_text.len()),
            (hi + delta).min(new_text.len()),
        ),
    };
    let (new_start, new_end) = if is_reversed {
        (new_hi, new_lo)
    } else {
        (new_lo, new_hi)
    };

    MoveLinesResult {
        text: new_text,
        selection_start: new_start,
        selection_end: new_end,
    }
}

/// Copies the entire line containing `cursor` when no text is selected.
///
/// Returns the line contents with a trailing `\n`, matching the empty-selection clipboard
/// behavior of [`cut_line`] (VS Code / Zed style). Returns `None` if `text` is empty.
pub fn copy_line(text: &str, cursor: usize) -> Option<String> {
    if text.is_empty() {
        return None;
    }

    let clamped_cursor = clamp_to_char_boundary(text, cursor);
    let lines = collect_lines(text);
    let line_idx = line_of_offset(&lines, clamped_cursor);
    let line = lines.get(line_idx)?;

    let mut copied = String::with_capacity(line.content.len() + 1);
    copied.push_str(line.content);
    copied.push('\n');
    Some(copied)
}

/// Cuts the entire line containing `cursor` when no text is selected, returning the updated
/// document, the cut line text (with trailing `\n`), and the updated cursor byte offset.
///
/// Returns `None` if `text` is empty.
pub fn cut_line(text: &str, cursor: usize) -> Option<CutLineResult> {
    if text.is_empty() {
        return None;
    }

    let clamped_cursor = clamp_to_char_boundary(text, cursor);
    let lines = collect_lines(text);
    let line_idx = line_of_offset(&lines, clamped_cursor);
    let line = lines.get(line_idx)?;
    let col = clamped_cursor.saturating_sub(line.start);

    let mut cut_text = String::with_capacity(line.content.len() + 1);
    cut_text.push_str(line.content);
    cut_text.push('\n');

    if lines.len() == 1 {
        return Some(CutLineResult {
            text: String::new(),
            cut_text,
            cursor: 0,
        });
    }

    let prefix = lines.get(..line_idx).unwrap_or(&[]);
    let suffix = lines.get(line_idx + 1..).unwrap_or(&[]);
    let new_text = join_line_groups(
        text.len().saturating_sub(line.content.len()),
        &[prefix, suffix],
    );

    let new_cursor = suffix.first().map_or_else(
        || {
            prefix.last().map_or(0, |prev_line| {
                let target = prev_line.start + col.min(prev_line.content.len());
                clamp_to_char_boundary(&new_text, target)
            })
        },
        |next_line| {
            let target = line.start + col.min(next_line.content.len());
            clamp_to_char_boundary(&new_text, target)
        },
    );

    Some(CutLineResult {
        text: new_text,
        cut_text,
        cursor: new_cursor,
    })
}

fn clamp_to_char_boundary(text: &str, offset: usize) -> usize {
    let mut idx = offset.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn collect_lines(text: &str) -> Vec<LineSpan<'_>> {
    let mut lines = Vec::new();
    let mut offset = 0usize;
    for segment in text.split('\n') {
        lines.push(LineSpan {
            start: offset,
            content: segment,
        });
        offset += segment.len() + 1;
    }
    lines
}

fn line_of_offset(lines: &[LineSpan<'_>], offset: usize) -> usize {
    lines
        .partition_point(|line| line.start <= offset)
        .saturating_sub(1)
}

fn join_line_groups(capacity: usize, groups: &[&[LineSpan<'_>]]) -> String {
    let mut out = String::with_capacity(capacity);
    let mut is_first = true;
    for group in groups {
        for line in *group {
            if !is_first {
                out.push('\n');
            }
            out.push_str(line.content);
            is_first = false;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use proptest::prelude::*;

    use super::{
        CutLineResult, MoveDirection, MoveLinesResult, compute_minimal_edit, copy_line, cut_line,
        duplicate_lines, move_lines,
    };

    #[test]
    fn compute_minimal_edit_handles_ascii_and_multibyte_utf16() -> Result<(), Box<dyn Error>> {
        assert_eq!(compute_minimal_edit("same", "same"), None);

        // Moving line 1 up in a multi-line file with surrogate-pair emoji (🦀 = 2 UTF-16 units).
        let old = "🦀 top\nalpha\nbeta\ntail";
        let new = "🦀 top\nbeta\nalpha\ntail";
        let edit = compute_minimal_edit(old, new).ok_or("expected minimal edit")?;

        let mut applied = old.to_owned();
        applied.replace_range(edit.byte_range.clone(), &edit.replacement);
        assert_eq!(applied, new);

        // Verify UTF-16 range maps cleanly onto UTF-16 code units.
        let old_u16: Vec<u16> = old.encode_utf16().collect();
        let rep_u16: Vec<u16> = edit.replacement.encode_utf16().collect();
        let mut applied_u16 = Vec::new();
        applied_u16.extend_from_slice(old_u16.get(..edit.utf16_range.start).unwrap_or(&[]));
        applied_u16.extend_from_slice(&rep_u16);
        applied_u16.extend_from_slice(old_u16.get(edit.utf16_range.end..).unwrap_or(&[]));
        assert_eq!(String::from_utf16(&applied_u16)?, new);
        Ok(())
    }

    #[test]
    fn single_line_moves_up_and_down_preserving_cursor() -> Result<(), Box<dyn Error>> {
        let text = "alpha\nbeta\ngamma";
        // Cursor at 't' in "beta" (offset 8).
        let up = move_lines(text, 8, 8, MoveDirection::Up).ok_or("expected Up to succeed")?;
        assert_eq!(up.text, "beta\nalpha\ngamma");
        assert_eq!(up.selection_start, 2);
        assert_eq!(up.selection_end, 2);
        assert_eq!(
            up.text.get(up.selection_start..up.selection_start + 1),
            Some("t")
        );

        let back = move_lines(
            &up.text,
            up.selection_start,
            up.selection_end,
            MoveDirection::Down,
        )
        .ok_or("expected Down to succeed")?;
        assert_eq!(back.text, text);
        assert_eq!(back.selection_start, 8);
        assert_eq!(back.selection_end, 8);
        Ok(())
    }

    #[test]
    fn multi_line_selection_and_trailing_col0_exclusion() -> Result<(), Box<dyn Error>> {
        let text = "one\ntwo\nthree\nfour\n";
        // Selection "two\nthree\n" ends at col 0 of "four" (offset 14) -> excludes "four".
        let down =
            move_lines(text, 4, 14, MoveDirection::Down).ok_or("expected Down to succeed")?;
        assert_eq!(down.text, "one\nfour\ntwo\nthree\n");
        assert_eq!(down.selection_start, 9);
        assert_eq!(down.selection_end, 19);
        assert_eq!(
            down.text.get(down.selection_start..down.selection_end),
            Some("two\nthree\n")
        );

        let up = move_lines(
            &down.text,
            down.selection_start,
            down.selection_end,
            MoveDirection::Up,
        )
        .ok_or("expected Up to succeed")?;
        assert_eq!(up.text, text);
        assert_eq!(up.selection_start, 4);
        assert_eq!(up.selection_end, 14);
        Ok(())
    }

    #[test]
    fn trailing_newline_and_no_trailing_newline_are_preserved() -> Result<(), Box<dyn Error>> {
        // Without trailing newline: moving first line down preserves absence of trailing newline.
        let no_nl =
            move_lines("aaa\nbbb", 1, 2, MoveDirection::Down).ok_or("expected Down to succeed")?;
        assert_eq!(no_nl.text, "bbb\naaa");
        assert_eq!(no_nl.selection_start, 5);
        assert_eq!(no_nl.selection_end, 6);

        // With trailing newline: moving first line down preserves trailing newline.
        let with_nl = move_lines("aaa\nbbb\n", 1, 2, MoveDirection::Down)
            .ok_or("expected Down to succeed")?;
        assert_eq!(with_nl.text, "bbb\naaa\n");
        assert_eq!(with_nl.selection_start, 5);
        assert_eq!(with_nl.selection_end, 6);

        // Moving last non-empty line up without trailing newline.
        let last_up =
            move_lines("aaa\nbbb", 5, 7, MoveDirection::Up).ok_or("expected Up to succeed")?;
        assert_eq!(last_up.text, "bbb\naaa");
        assert_eq!(last_up.selection_start, 1);
        assert_eq!(last_up.selection_end, 3);
        Ok(())
    }

    #[test]
    fn boundary_moves_return_none() {
        assert_eq!(move_lines("", 0, 0, MoveDirection::Up), None);
        assert_eq!(move_lines("", 0, 0, MoveDirection::Down), None);
        assert_eq!(move_lines("single", 0, 3, MoveDirection::Up), None);
        assert_eq!(move_lines("single", 0, 3, MoveDirection::Down), None);
        assert_eq!(move_lines("a\nb", 0, 1, MoveDirection::Up), None);
        assert_eq!(move_lines("a\nb", 2, 3, MoveDirection::Down), None);
    }

    #[test]
    fn utf8_multibyte_characters_preserve_exact_byte_offsets() -> Result<(), Box<dyn Error>> {
        let text = "äöüß\n🦀 Rust\nüber";
        // "äöüß" is 8 bytes, '\n' is 1 byte -> "🦀 Rust" starts at byte 9.
        // '🦀' is 4 bytes -> "Rust" starts at byte 14..18.
        let start = 9;
        let end = 18;
        assert_eq!(text.get(start..end), Some("🦀 Rust"));

        let up = move_lines(text, start, end, MoveDirection::Up).ok_or("expected Up to succeed")?;
        assert_eq!(up.text, "🦀 Rust\näöüß\nüber");
        assert_eq!(up.selection_start, 0);
        assert_eq!(up.selection_end, 9);
        assert_eq!(
            up.text.get(up.selection_start..up.selection_end),
            Some("🦀 Rust")
        );

        // Non-boundary byte offset clamps cleanly to the preceding char boundary.
        let unaligned = move_lines(text, 10, 11, MoveDirection::Up)
            .ok_or("expected unaligned Up to succeed")?;
        assert!(unaligned.text.is_char_boundary(unaligned.selection_start));
        assert!(unaligned.text.is_char_boundary(unaligned.selection_end));
        assert_eq!(unaligned.selection_start, 0);
        assert_eq!(unaligned.selection_end, 0);
        Ok(())
    }

    fn char_boundaries(s: &str) -> Vec<usize> {
        s.char_indices()
            .map(|(idx, _)| idx)
            .chain(std::iter::once(s.len()))
            .collect()
    }

    #[test]
    fn duplicate_lines_supports_single_and_multi_line_up_and_down() {
        let text = "alpha\nbeta\ngamma";
        // Cursor at 't' in "beta" (offset 8).
        let down = duplicate_lines(text, 8, 8, MoveDirection::Down);
        assert_eq!(down.text, "alpha\nbeta\nbeta\ngamma");
        assert_eq!(down.selection_start, 13);
        assert_eq!(down.selection_end, 13);
        assert_eq!(
            down.text
                .get(down.selection_start..down.selection_start + 1),
            Some("t")
        );

        let up = duplicate_lines(text, 8, 8, MoveDirection::Up);
        assert_eq!(up.text, "alpha\nbeta\nbeta\ngamma");
        assert_eq!(up.selection_start, 8);
        assert_eq!(up.selection_end, 8);

        // Multi-line selection ending at col 0 excludes the following line.
        let multi = duplicate_lines("one\ntwo\nthree\nfour\n", 4, 14, MoveDirection::Down);
        assert_eq!(multi.text, "one\ntwo\nthree\ntwo\nthree\nfour\n");
        assert_eq!(
            multi.text.get(multi.selection_start..multi.selection_end),
            Some("two\nthree\n")
        );
    }

    #[test]
    fn copy_line_matches_cut_line_clipboard_text() {
        assert_eq!(copy_line("", 0), None);
        assert_eq!(copy_line("only", 2).as_deref(), Some("only\n"));
        assert_eq!(
            copy_line("alpha\nbeta\ngamma", 8).as_deref(),
            Some("beta\n")
        );
        assert_eq!(copy_line("alpha\nbeta", 8).as_deref(), Some("beta\n"));
        // "äöü" is 6 bytes + '\n' is 1 byte -> "🦀 Rust" starts at byte 7.
        assert_eq!(
            copy_line("äöü\n🦀 Rust\nend", 7).as_deref(),
            Some("🦀 Rust\n")
        );
    }

    #[test]
    fn cut_line_handles_middle_last_single_and_empty_documents() -> Result<(), Box<dyn Error>> {
        assert_eq!(cut_line("", 0), None);

        let single = cut_line("only", 2).ok_or("expected single line cut")?;
        assert_eq!(
            single,
            CutLineResult {
                text: String::new(),
                cut_text: String::from("only\n"),
                cursor: 0,
            }
        );

        let middle = cut_line("alpha\nbeta\ngamma", 8).ok_or("expected middle line cut")?;
        assert_eq!(middle.text, "alpha\ngamma");
        assert_eq!(middle.cut_text, "beta\n");
        assert_eq!(middle.cursor, 8);

        let last = cut_line("alpha\nbeta", 8).ok_or("expected last line cut")?;
        assert_eq!(last.text, "alpha");
        assert_eq!(last.cut_text, "beta\n");
        assert_eq!(last.cursor, 2);

        // "äöü" is 6 bytes + '\n' is 1 byte -> "🦀 Rust" starts at byte 7.
        let utf8 = cut_line("äöü\n🦀 Rust\nend", 7).ok_or("expected utf8 cut")?;
        assert_eq!(utf8.text, "äöü\nend");
        assert_eq!(utf8.cut_text, "🦀 Rust\n");
        assert!(utf8.text.is_char_boundary(utf8.cursor));
        Ok(())
    }

    proptest! {
        #[test]
        fn duplicate_and_cut_always_produce_valid_char_boundaries(
            text in "[a-zäöüß🦀 \n]{0,64}",
            start_seed in 0usize..128,
            end_seed in 0usize..128,
        ) {
            let boundaries = char_boundaries(&text);
            let sel_start = boundaries.get(start_seed % boundaries.len()).copied().unwrap_or(0);
            let sel_end = boundaries.get(end_seed % boundaries.len()).copied().unwrap_or(0);

            for dir in [MoveDirection::Up, MoveDirection::Down] {
                let dup = duplicate_lines(&text, sel_start, sel_end, dir);
                prop_assert!(dup.text.len() > text.len());
                prop_assert!(dup.text.is_char_boundary(dup.selection_start));
                prop_assert!(dup.text.is_char_boundary(dup.selection_end));
            }

            let copied = copy_line(&text, sel_start);
            if let Some(ref line) = copied {
                prop_assert!(line.ends_with('\n'));
            }

            if let Some(cut) = cut_line(&text, sel_start) {
                prop_assert!(cut.text.is_char_boundary(cut.cursor));
                prop_assert!(cut.cut_text.ends_with('\n'));
                prop_assert_eq!(copied.as_ref(), Some(&cut.cut_text));
            }
        }

        #[test]
        fn move_up_then_down_round_trips_text_and_selection(
            text in "[a-zäöüß🦀 \n]{0,64}",
            start_seed in 0usize..128,
            end_seed in 0usize..128,
        ) {
            let boundaries = char_boundaries(&text);
            let sel_start = boundaries.get(start_seed % boundaries.len()).copied().unwrap_or(0);
            let sel_end = boundaries.get(end_seed % boundaries.len()).copied().unwrap_or(0);

            if let Some(MoveLinesResult {
                text: moved_up,
                selection_start: up_start,
                selection_end: up_end,
            }) = move_lines(&text, sel_start, sel_end, MoveDirection::Up)
            {
                prop_assert_eq!(moved_up.len(), text.len());
                prop_assert!(moved_up.is_char_boundary(up_start));
                prop_assert!(moved_up.is_char_boundary(up_end));

                let round_tripped = move_lines(&moved_up, up_start, up_end, MoveDirection::Down);
                prop_assert_eq!(
                    round_tripped,
                    Some(MoveLinesResult {
                        text,
                        selection_start: sel_start,
                        selection_end: sel_end,
                    })
                );
            }
        }
        #[test]
        fn minimal_edit_always_reconstructs_target_in_utf8_and_utf16(
            old in "[a-zäöüß🦀 \n]{0,48}",
            new in "[a-zäöüß🦀 \n]{0,48}",
        ) {
            match compute_minimal_edit(&old, &new) {
                None => prop_assert_eq!(old, new),
                Some(edit) => {
                    prop_assert!(old.is_char_boundary(edit.byte_range.start));
                    prop_assert!(old.is_char_boundary(edit.byte_range.end));
                    let mut rebuilt = old.clone();
                    rebuilt.replace_range(edit.byte_range.clone(), &edit.replacement);
                    prop_assert_eq!(&rebuilt, &new);

                    let old_u16: Vec<u16> = old.encode_utf16().collect();
                    let rep_u16: Vec<u16> = edit.replacement.encode_utf16().collect();
                    let mut rebuilt_u16 = Vec::new();
                    rebuilt_u16.extend_from_slice(old_u16.get(..edit.utf16_range.start).unwrap_or(&[]));
                    rebuilt_u16.extend_from_slice(&rep_u16);
                    rebuilt_u16.extend_from_slice(old_u16.get(edit.utf16_range.end..).unwrap_or(&[]));
                    prop_assert_eq!(String::from_utf16(&rebuilt_u16).ok(), Some(new));
                }
            }
        }
    }
}
