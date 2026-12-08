//! The inline diff of a proposal: which lines it removes and adds, and where the editor shows
//! the prompt field and the added lines, in buffer rows.

use std::ops::Range;

/// Height of the prompt field block in logical pixels, before UI scaling.
const PROMPT_BLOCK_PX: f32 = 58.0;
/// Extra height while the block shows a note (an error or why a proposal was dropped).
const NOTE_PX: f32 = 18.0;

/// What a proposal changes in the target's lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LineDiff {
    /// Unchanged lines before the change.
    pub(crate) head: usize,
    /// The target's lines (counted from its first line) the proposal removes.
    pub(crate) removed: Range<usize>,
    /// The lines that take their place, without line breaks.
    pub(crate) added: Vec<String>,
}

impl LineDiff {
    /// Whether the proposal leaves the lines as they are.
    pub(crate) fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.added.is_empty()
    }
}

/// The lines that differ between `old` and `new`, as one block: lines equal at the start and at
/// the end of both are left out. A `\r` before a line break is ignored.
pub(crate) fn line_diff(old: &str, new: &str) -> LineDiff {
    let old: Vec<&str> = split_lines(old);
    let new: Vec<&str> = split_lines(new);
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let max_tail = old.len().min(new.len()) - head;
    let tail = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(max_tail)
        .take_while(|(a, b)| a == b)
        .count();
    let added = new
        .get(head..new.len() - tail)
        .unwrap_or_default()
        .iter()
        .map(|line| (*line).to_owned())
        .collect();
    LineDiff {
        head,
        removed: head..old.len() - tail,
        added,
    }
}

fn split_lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

/// Where the added lines of a proposal stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AddedPlacement {
    /// In blank rows below this buffer row.
    BelowRow(usize),
    /// Right below the prompt field, above the target's first line (nothing kept before them).
    BelowPrompt,
}

/// Where the inline edit draws, in buffer rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BlockLayout {
    /// The target's first row; the prompt field stands in blank rows above it.
    pub(crate) first_row: usize,
    pub(crate) prompt_rows: usize,
    /// Rows tinted as removed.
    pub(crate) removed_rows: Range<usize>,
    pub(crate) added: AddedPlacement,
    pub(crate) added_rows: usize,
}

/// Blank rows the editor shows beside one buffer row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpacerRows {
    pub(crate) row: usize,
    pub(crate) rows: usize,
    pub(crate) above: bool,
}

impl BlockLayout {
    /// The layout for a target starting at `first_row`, with a proposal's `diff` once there is one.
    pub(crate) fn new(first_row: usize, prompt_rows: usize, diff: Option<&LineDiff>) -> Self {
        let Some(diff) = diff else {
            return Self {
                first_row,
                prompt_rows,
                removed_rows: first_row..first_row,
                added: AddedPlacement::BelowPrompt,
                added_rows: 0,
            };
        };
        let removed_rows = first_row + diff.removed.start..first_row + diff.removed.end;
        let added = if !diff.removed.is_empty() {
            AddedPlacement::BelowRow(removed_rows.end - 1)
        } else if diff.head > 0 {
            AddedPlacement::BelowRow(first_row + diff.head - 1)
        } else {
            AddedPlacement::BelowPrompt
        };
        Self {
            first_row,
            prompt_rows,
            removed_rows,
            added,
            added_rows: diff.added.len(),
        }
    }

    /// The blank rows to reserve: the prompt field (and added lines right below it) above the
    /// first row, and added lines below a row.
    pub(crate) fn spacers(&self) -> Vec<SpacerRows> {
        let mut above = self.prompt_rows;
        let mut spacers = Vec::with_capacity(2);
        match self.added {
            AddedPlacement::BelowPrompt => above += self.added_rows,
            AddedPlacement::BelowRow(row) if self.added_rows > 0 => spacers.push(SpacerRows {
                row,
                rows: self.added_rows,
                above: false,
            }),
            AddedPlacement::BelowRow(_) => {}
        }
        spacers.insert(
            0,
            SpacerRows {
                row: self.first_row,
                rows: above,
                above: true,
            },
        );
        spacers
    }
}

/// Rows of editor line height the prompt field block needs.
pub(crate) fn prompt_rows(line_height: f32, ui_scale: f32, has_note: bool) -> usize {
    let height = (PROMPT_BLOCK_PX + if has_note { NOTE_PX } else { 0.0 }) * ui_scale.max(0.5);
    let rows = (height / line_height.max(1.0)).ceil();
    // Saturating float-to-int conversion; the value is small and positive.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small positive row count"
    )]
    let rows = rows as usize;
    rows.max(2)
}

/// `line` with tabs expanded to the next multiple of `tab_size` columns, as the editor draws them.
pub(crate) fn expand_tabs(line: &str, tab_size: usize) -> String {
    let tab_size = tab_size.max(1);
    let mut out = String::with_capacity(line.len());
    let mut column = 0;
    for c in line.chars() {
        if c == '\t' {
            let width = tab_size - column % tab_size;
            out.extend(std::iter::repeat_n(' ', width));
            column += width;
        } else {
            out.push(c);
            column += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests;
