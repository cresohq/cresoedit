//! Plain text of the scrollback and the viewport, and the matching behind Find in a terminal.
//!
//! Matching compares the `char`s of the rows; positions in a [`TerminalMatch`] are grid columns,
//! where a wide glyph covers two (see [`CellLayout`]).

use crate::cells::CellLayout;

/// One terminal row as plain text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextRow {
    /// The row's characters: empty cells between glyphs are spaces, trailing empty cells dropped.
    pub text: String,
    /// `true` when the row continues on the next row (a soft wrap, not a line break).
    pub soft_wrapped: bool,
    /// Grid columns of [`Self::text`].
    pub cells: CellLayout,
}

/// Plain text of the whole terminal: scrollback rows (oldest first), then the live viewport.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TerminalText {
    /// Every row, oldest first. Row `scrollback_len` is the top row of the live viewport.
    pub rows: Vec<TextRow>,
    /// Number of scrollback rows above the live viewport.
    pub scrollback_len: usize,
    /// Viewport height in rows.
    pub num_rows: u16,
    /// Session revision the text was captured at.
    pub revision: u64,
}

/// A position in [`TerminalText`]: a row (`0` = oldest scrollback row) and a column on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextPos {
    /// Row index into [`TerminalText::rows`].
    pub row: usize,
    /// Grid column on that row.
    pub col: usize,
}

impl TextPos {
    /// Creates a position.
    #[must_use]
    pub const fn new(row: usize, col: usize) -> Self {
        Self { row, col }
    }
}

/// One occurrence of the query. A match in a soft-wrapped line can continue on following rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TerminalMatch {
    /// First column of the match.
    pub start: TextPos,
    /// Just past the last column of the match, on the row of its last character.
    pub end: TextPos,
}

impl TerminalMatch {
    /// The columns `[start, end)` the match covers on `row`, or `None` when it does not touch
    /// the row. On a row the match continues past, the end is `usize::MAX` (the end of the row).
    #[must_use]
    pub const fn columns_on_row(&self, row: usize) -> Option<(usize, usize)> {
        if row < self.start.row || row > self.end.row {
            return None;
        }
        let start = if row == self.start.row {
            self.start.col
        } else {
            0
        };
        let end = if row == self.end.row {
            self.end.col
        } else {
            usize::MAX
        };
        Some((start, end))
    }
}

/// Finds every occurrence of `query` in `rows`, in order and without overlaps.
///
/// Soft-wrapped rows are joined first, so a match can run across a wrap. Without `match_case`
/// characters are compared in lowercase. An empty query finds nothing.
#[must_use]
pub fn find_matches(rows: &[TextRow], query: &str, match_case: bool) -> Vec<TerminalMatch> {
    let needle: Vec<char> = query.chars().map(|ch| fold(ch, match_case)).collect();
    let mut matches = Vec::new();
    if needle.is_empty() {
        return matches;
    }
    let mut line: Vec<char> = Vec::new();
    // `(row index, offset of the row's first char in `line`)` for each row of the line.
    let mut row_starts: Vec<(usize, usize)> = Vec::new();
    let mut next_row = 0;
    while next_row < rows.len() {
        line.clear();
        row_starts.clear();
        while let Some(row) = rows.get(next_row) {
            row_starts.push((next_row, line.len()));
            line.extend(row.text.chars().map(|ch| fold(ch, match_case)));
            next_row += 1;
            if !row.soft_wrapped {
                break;
            }
        }
        find_in_line(&line, &needle, &row_starts, rows, &mut matches);
    }
    matches
}

/// Pushes the matches of `needle` in one logical `line` (see [`find_matches`]).
fn find_in_line(
    line: &[char],
    needle: &[char],
    row_starts: &[(usize, usize)],
    rows: &[TextRow],
    matches: &mut Vec<TerminalMatch>,
) {
    let Some(first) = needle.first() else {
        return;
    };
    let len = needle.len();
    let mut offset = 0;
    while offset + len <= line.len() {
        let hit = line.get(offset) == Some(first)
            && line
                .get(offset..offset + len)
                .is_some_and(|window| window == needle);
        if !hit {
            offset += 1;
            continue;
        }
        let start = position_at(row_starts, offset);
        let last = position_at(row_starts, offset + len - 1);
        let layout = |row: usize| rows.get(row).map(|text_row| &text_row.cells);
        let start_col =
            layout(start.row).map_or(start.col, |cells| cells.cell_of_char(start.col).0);
        let end_col = layout(last.row).map_or(last.col + 1, |cells| {
            let (col, width) = cells.cell_of_char(last.col);
            col + width
        });
        matches.push(TerminalMatch {
            start: TextPos::new(start.row, start_col),
            end: TextPos::new(last.row, end_col),
        });
        offset += len;
    }
}

/// The row and `char` index of the character at `offset` in a logical line.
fn position_at(row_starts: &[(usize, usize)], offset: usize) -> TextPos {
    let index = row_starts
        .partition_point(|(_, start)| *start <= offset)
        .saturating_sub(1);
    let (row, start) = row_starts.get(index).copied().unwrap_or_default();
    TextPos::new(row, offset - start)
}

/// `ch` as compared: itself with `match_case`, else its lowercase form when that is one
/// character (so `char` indices keep matching the row text).
fn fold(ch: char, match_case: bool) -> char {
    if match_case {
        return ch;
    }
    let mut lower = ch.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(single), None) => single,
        _ => ch,
    }
}

/// The scrollback offset (lines above the live bottom) that shows `row` of a [`TerminalText`]
/// with `scrollback_len` scrollback rows in a viewport of `num_rows` rows.
///
/// Keeps `current_offset` when the row is already visible; otherwise centers the row as far as
/// the history allows.
#[must_use]
pub fn scroll_offset_to_reveal(
    row: usize,
    scrollback_len: usize,
    num_rows: u16,
    current_offset: usize,
) -> usize {
    let num_rows = usize::from(num_rows.max(1));
    let current_offset = current_offset.min(scrollback_len);
    let top = scrollback_len - current_offset;
    if (top..top + num_rows).contains(&row) {
        return current_offset;
    }
    let wanted_top = row.saturating_sub(num_rows / 2);
    scrollback_len.saturating_sub(wanted_top)
}

#[cfg(test)]
mod tests;
