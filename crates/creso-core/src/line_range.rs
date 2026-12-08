//! Line commands (Move, Duplicate, Cut Line, Toggle Line Comment) on a [`Rope`] that read and
//! rewrite only the lines they touch.
//!
//! Each command copies a small window of whole lines around the selection out of the rope, runs
//! the string version from [`crate::line_ops`] or [`crate::comment`] on that window, and returns
//! the one edit that turns the old window into the new one. The work depends on the size of the
//! selection, not of the document, so the commands stay instant in multi-megabyte files.

use std::ops::Range;

use ropey::{LineType, Rope};

use crate::{
    LanguageId, MoveDirection, MoveLinesResult, compute_minimal_edit, cut_line, duplicate_lines,
    move_lines, toggle_line_comment,
};

/// Bytes the window reaches back before the first selected line.
///
/// Uncommenting can shift the selection start back by the removed delimiters (at most
/// `"<!--"`, `"-->"`, and two spaces), so the window must hold that many bytes before the
/// selection for the result to match the whole-document version exactly.
const BYTES_BEFORE_SELECTION: usize = 32;

/// Lines the window reaches past the last selected line. Moving a block down needs the line
/// below it and the start of the one after that.
const LINES_AFTER_SELECTION: usize = 2;

/// One edit to the lines a command touched, plus the selection afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineRangeEdit {
    /// UTF-8 byte range in the old text to replace. Empty with an empty `replacement` when the
    /// command leaves the text as it was.
    pub byte_range: Range<usize>,
    /// Text that replaces `byte_range`.
    pub replacement: String,
    /// Selection anchor afterwards (UTF-8 byte offset in the new text).
    pub selection_start: usize,
    /// Selection head afterwards (UTF-8 byte offset in the new text). Smaller than
    /// `selection_start` for a backward selection.
    pub selection_end: usize,
}

impl LineRangeEdit {
    /// Whether the edit leaves the text unchanged (only the selection moves).
    #[must_use]
    pub const fn is_noop(&self) -> bool {
        self.byte_range.start == self.byte_range.end && self.replacement.is_empty()
    }
}

/// Line-range version of [`move_lines`]: moves the lines covered by the selection one line up or
/// down. Returns `None` at the document boundary.
#[must_use]
pub fn move_lines_in_rope(
    rope: &Rope,
    selection_start: usize,
    selection_end: usize,
    direction: MoveDirection,
) -> Option<LineRangeEdit> {
    let window = LineWindow::around(rope, selection_start, selection_end)?;
    let (start, end) = window.local(selection_start, selection_end);
    let moved = move_lines(&window.text, start, end, direction)?;
    Some(window.edit(&moved))
}

/// Line-range version of [`duplicate_lines`]: duplicates the lines covered by the selection.
#[must_use]
pub fn duplicate_lines_in_rope(
    rope: &Rope,
    selection_start: usize,
    selection_end: usize,
    direction: MoveDirection,
) -> Option<LineRangeEdit> {
    let window = LineWindow::around(rope, selection_start, selection_end)?;
    let (start, end) = window.local(selection_start, selection_end);
    let duplicated = duplicate_lines(&window.text, start, end, direction);
    Some(window.edit(&duplicated))
}

/// Line-range version of [`toggle_line_comment`]. Returns `None` when `language` has no comment
/// syntax.
#[must_use]
pub fn toggle_line_comment_in_rope(
    rope: &Rope,
    selection_start: usize,
    selection_end: usize,
    language: LanguageId,
) -> Option<LineRangeEdit> {
    let window = LineWindow::around(rope, selection_start, selection_end)?;
    let (start, end) = window.local(selection_start, selection_end);
    let toggled = toggle_line_comment(&window.text, start, end, language)?;
    Some(window.edit(&toggled))
}

/// Line-range version of [`cut_line`]: removes the line holding `cursor`. Returns the edit
/// (with the caret as an empty selection) and the cut line with its trailing `\n`, or `None` for
/// an empty document.
#[must_use]
pub fn cut_line_in_rope(rope: &Rope, cursor: usize) -> Option<(LineRangeEdit, String)> {
    let window = LineWindow::around(rope, cursor, cursor)?;
    let (local_cursor, _) = window.local(cursor, cursor);
    let cut = cut_line(&window.text, local_cursor)?;
    let edit = window.edit(&MoveLinesResult {
        text: cut.text,
        selection_start: cut.cursor,
        selection_end: cut.cursor,
    });
    Some((edit, cut.cut_text))
}

/// Whole lines copied out of a rope around a selection.
struct LineWindow {
    /// Byte offset of the window in the rope (always a line start).
    start: usize,
    /// The window's text, without the `\n` that ends its last line.
    text: String,
}

impl LineWindow {
    /// Copies the lines from one line (and [`BYTES_BEFORE_SELECTION`]) before the selection to
    /// [`LINES_AFTER_SELECTION`] lines after it.
    fn around(rope: &Rope, selection_start: usize, selection_end: usize) -> Option<Self> {
        let len = rope.len();
        let lo = rope.floor_char_boundary(selection_start.min(selection_end).min(len));
        let hi = rope.floor_char_boundary(selection_start.max(selection_end).min(len));
        let lines = rope.len_lines(LineType::LF);
        let last_line = lines.saturating_sub(1);

        let first = rope.byte_to_line_idx(lo, LineType::LF);
        let first_start = rope.line_to_byte_idx(first, LineType::LF);
        let back_line = rope.byte_to_line_idx(
            first_start.saturating_sub(BYTES_BEFORE_SELECTION),
            LineType::LF,
        );
        let window_first = back_line.min(first.saturating_sub(1));
        let window_last = rope
            .byte_to_line_idx(hi, LineType::LF)
            .saturating_add(LINES_AFTER_SELECTION)
            .min(last_line);

        let start = rope.line_to_byte_idx(window_first, LineType::LF);
        let end = if window_last < last_line {
            // The `\n` that ends the window's last line stays outside the window.
            rope.line_to_byte_idx(window_last + 1, LineType::LF)
                .saturating_sub(1)
        } else {
            len
        };
        let text = rope.try_slice(start..end).ok()?.to_string();
        Some(Self { start, text })
    }

    /// Converts rope offsets of the selection into window offsets.
    fn local(&self, selection_start: usize, selection_end: usize) -> (usize, usize) {
        let to_local = |offset: usize| offset.saturating_sub(self.start).min(self.text.len());
        (to_local(selection_start), to_local(selection_end))
    }

    /// The edit that turns this window into `result.text`, in rope offsets.
    fn edit(&self, result: &MoveLinesResult) -> LineRangeEdit {
        let (byte_range, replacement) = compute_minimal_edit(&self.text, &result.text).map_or(
            (self.start..self.start, String::new()),
            |edit| {
                let range = edit.byte_range;
                (
                    self.start + range.start..self.start + range.end,
                    edit.replacement,
                )
            },
        );
        LineRangeEdit {
            byte_range,
            replacement,
            selection_start: self.start + result.selection_start,
            selection_end: self.start + result.selection_end,
        }
    }
}

#[cfg(test)]
mod tests;
