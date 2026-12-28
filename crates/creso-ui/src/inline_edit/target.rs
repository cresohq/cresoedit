//! Which text an inline edit replaces, and how that place follows later edits of the buffer.

use std::ops::Range;

use creso_core::Rope;
use creso_kit::component::input::RopeExt as _;

/// Lines of context sent before and after the selection, at most.
const CONTEXT_LINES: usize = 60;
/// Bytes of context sent on each side of the selection, at most.
const CONTEXT_BYTES: usize = 6_000;
/// Largest selection an inline edit accepts.
pub(crate) const MAX_SELECTION_BYTES: usize = 64 * 1024;

/// The place an inline edit works on, in byte offsets of the buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EditTarget {
    /// What the replacement goes into: the selection, or the cursor's line without a selection.
    pub(crate) range: Range<usize>,
    /// The whole lines around `range`, without the line break after the last one. The diff
    /// shows these lines, and an edit that touches them makes a proposal stale.
    pub(crate) lines: Range<usize>,
}

/// One change of the buffer, in byte offsets (`old_end` before it, `new_end` after it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BufferEdit {
    pub(crate) start: usize,
    pub(crate) old_end: usize,
    pub(crate) new_end: usize,
}

/// The text the agent sees around the selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TargetText {
    /// Up to [`CONTEXT_LINES`] lines before the selection, with the start of its first line.
    pub(crate) before: String,
    pub(crate) selection: String,
    /// The rest of the selection's last line and up to [`CONTEXT_LINES`] lines after it.
    pub(crate) after: String,
    /// The text of [`EditTarget::lines`], kept to check the place before applying.
    pub(crate) lines: String,
}

impl EditTarget {
    /// The target for a selection (`start..end`, either order). An empty selection targets the
    /// line it is on. A selection that ends right after a line break leaves that break out, so
    /// selecting whole lines by dragging to the start of the next line keeps the next line.
    pub(crate) fn from_selection(text: &Rope, selection: Range<usize>) -> Self {
        let len = text.len();
        let a = text.floor_char_boundary(selection.start.min(len));
        let b = text.floor_char_boundary(selection.end.min(len));
        let start = a.min(b);
        let mut end = a.max(b);
        if end > start && text.char_at(end - 1) == Some('\n') {
            end -= 1;
            if end > start && text.char_at(end - 1) == Some('\r') {
                end -= 1;
            }
        }
        let first_row = text.offset_to_point(start).row;
        let last_row = text.offset_to_point(end).row;
        let lines = text.line_start_offset(first_row)..line_content_end(text, last_row);
        let range = if start == end {
            lines.clone()
        } else {
            start..end
        };
        Self { range, lines }
    }

    /// Zero-based row of the first line.
    pub(crate) fn first_row(&self, text: &Rope) -> usize {
        text.offset_to_point(self.lines.start).row
    }

    /// Zero-based row of the last line.
    pub(crate) fn last_row(&self, text: &Rope) -> usize {
        text.offset_to_point(self.lines.end).row
    }

    /// The selection, its lines, and the context around it, read from `text`.
    pub(crate) fn read(&self, text: &Rope) -> Option<TargetText> {
        let first_row = self.first_row(text);
        let last_row = self.last_row(text);
        let mut before_row = first_row.saturating_sub(CONTEXT_LINES);
        let earliest = self.range.start.saturating_sub(CONTEXT_BYTES);
        if text.line_start_offset(before_row) < earliest {
            before_row = (text.offset_to_point(earliest).row + 1).min(first_row);
        }
        let before_start = text.line_start_offset(before_row).min(self.range.start);
        let mut after_row = last_row.saturating_add(CONTEXT_LINES);
        let latest = self.range.end.saturating_add(CONTEXT_BYTES).min(text.len());
        if line_content_end(text, after_row) > latest {
            after_row = text
                .offset_to_point(latest)
                .row
                .saturating_sub(1)
                .max(last_row);
        }
        let after_end = line_content_end(text, after_row).max(self.range.end);
        Some(TargetText {
            before: slice(text, before_start..self.range.start)?,
            selection: slice(text, self.range.clone())?,
            after: slice(text, self.range.end..after_end)?,
            lines: slice(text, self.lines.clone())?,
        })
    }

    /// Follows one buffer edit. Returns `true` when the edit touched the target's lines (or the
    /// line breaks around them); the ranges then grow or shrink over what the edit inserted or
    /// removed. Edits before the lines move them, edits after them change nothing.
    pub(crate) fn follow(&mut self, edit: BufferEdit) -> bool {
        let touched = edit.start <= self.lines.end && edit.old_end >= self.lines.start;
        self.range = map_range(&self.range, edit);
        self.lines = map_range(&self.lines, edit);
        touched
    }
}

/// Whether the text at the target is still what the proposal was made for.
pub(crate) fn still_matches(text: &Rope, target: &EditTarget, snapshot: &TargetText) -> bool {
    slice(text, target.lines.clone()).as_deref() == Some(snapshot.lines.as_str())
        && slice(text, target.range.clone()).as_deref() == Some(snapshot.selection.as_str())
}

fn map_range(range: &Range<usize>, edit: BufferEdit) -> Range<usize> {
    let shift = |offset: usize| offset - edit.old_end + edit.new_end;
    let start = if range.start <= edit.start {
        range.start
    } else if range.start >= edit.old_end {
        shift(range.start)
    } else {
        edit.start
    };
    let end = if range.end < edit.start {
        range.end
    } else if range.end >= edit.old_end {
        shift(range.end)
    } else {
        edit.new_end
    };
    start..end.max(start)
}

/// End of `row`'s text: before its `\n`, and before a `\r` in front of it.
fn line_content_end(text: &Rope, row: usize) -> usize {
    let start = text.line_start_offset(row);
    let end = text.line_end_offset(row).max(start);
    if end > start && text.char_at(end - 1) == Some('\r') {
        end - 1
    } else {
        end
    }
}

/// `text[range]`, or `None` when the range is not inside the text on char boundaries (a target
/// can be stale after an undo that did not report its edits; `try_slice` in this ropey beta still
/// panics out of bounds).
pub(crate) fn slice(text: &Rope, range: Range<usize>) -> Option<String> {
    let on_boundary = |offset: usize| text.floor_char_boundary(offset) == offset;
    let valid = range.start <= range.end
        && range.end <= text.len()
        && on_boundary(range.start)
        && on_boundary(range.end);
    valid
        .then(|| text.try_slice(range).ok())
        .flatten()
        .map(|slice| slice.to_string())
}

#[cfg(test)]
mod tests;
