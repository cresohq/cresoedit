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
mod tests;
