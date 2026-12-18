//! Soft-wrap reflow for terminal width changes.
//!
//! `vt100` truncates or pads rows when the column count changes. Real terminals
//! instead unwrap soft-wrapped runs and re-wrap them at the new width so text is
//! not permanently lost when the panel is narrowed and widened again.
//!
//! The emulator captures every physical row with its cell attributes
//! ([`StyledRow`]); [`plan_reflow`] turns them into a byte stream that, fed into
//! a fresh parser at the new width, redraws the same text with the same colors,
//! plus where the cursor belongs afterwards.

mod sgr;

use std::ops::Range;

use crate::cells::CellLayout;
use crate::snapshot::TerminalColor;

/// One physical grid row as plain text, used by Find (see [`crate::search`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PhysicalRow {
    pub(crate) text: String,
    /// `true` when this row soft-wraps into the next physical row.
    pub(crate) soft_wrapped: bool,
    /// Grid columns of [`Self::text`].
    pub(crate) cells: CellLayout,
}

/// Drawing attributes of one cell (the subset `vt100` keeps per cell).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the independent SGR flags vt100 stores per cell"
)]
pub(crate) struct CellAttrs {
    pub(crate) fg: TerminalColor,
    pub(crate) bg: TerminalColor,
    pub(crate) bold: bool,
    pub(crate) dim: bool,
    pub(crate) italic: bool,
    pub(crate) underline: bool,
    pub(crate) inverse: bool,
}

impl CellAttrs {
    /// `true` when a blank cell with these attributes is visible on screen.
    pub(crate) const fn has_visible_blank(self) -> bool {
        !matches!(self.bg, TerminalColor::Default) || self.inverse || self.underline
    }
}

/// Display width of one captured cell (kept small: rows are captured for all scrollback).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CellExtent {
    /// Display width in columns (`1`, or `2` for wide characters).
    width: u8,
    /// `true` for a cell nothing was printed into (captured as a space).
    blank: bool,
}

/// Cells from `start` up to the next run share `attrs`; their text starts at `byte_start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StyleRun {
    start: usize,
    byte_start: usize,
    attrs: CellAttrs,
}

/// One physical grid row with cell attributes, captured before a width change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct StyledRow {
    text: String,
    cells: Vec<CellExtent>,
    runs: Vec<StyleRun>,
    /// Byte offset in `text` where the last printed (non-blank) cell starts.
    last_printed_start: usize,
    /// Attributes of styled blanks that ran to the right edge of a hard-ended row;
    /// replayed as an erase to the end of the new row instead of as spaces.
    fill: Option<CellAttrs>,
    /// `true` when this row soft-wraps into the next physical row.
    pub(crate) soft_wrapped: bool,
}

impl StyledRow {
    /// Appends one cell. `contents` is `None` for a cell nothing was printed into.
    pub(crate) fn push_cell(&mut self, contents: Option<&str>, wide: bool, attrs: CellAttrs) {
        if self.runs.last().is_none_or(|run| run.attrs != attrs) {
            self.runs.push(StyleRun {
                start: self.cells.len(),
                byte_start: self.text.len(),
                attrs,
            });
        }
        if contents.is_some() {
            self.last_printed_start = self.text.len();
        }
        self.text.push_str(contents.unwrap_or(" "));
        self.cells.push(CellExtent {
            width: if wide { 2 } else { 1 },
            blank: contents.is_none(),
        });
    }

    /// Drops unstyled blank cells at the end of the row. On a hard-ended row, styled
    /// blanks that reach the right edge become [`Self::fill`].
    pub(crate) fn trim_trailing_blanks(&mut self) {
        let full_len = self.cells.len();
        while self.cells.last().is_some_and(|cell| cell.blank)
            && !self.last_attrs().has_visible_blank()
        {
            self.drop_trailing_blanks(1);
        }
        if self.soft_wrapped || self.cells.len() != full_len {
            return;
        }
        let Some(run) = self.runs.last().copied() else {
            return;
        };
        let tail = self.cells.get(run.start..).unwrap_or_default();
        let blanks = tail.iter().rev().take_while(|cell| cell.blank).count();
        if blanks > 0 {
            self.fill = Some(run.attrs);
            self.drop_trailing_blanks(blanks);
        }
    }

    fn last_attrs(&self) -> CellAttrs {
        self.runs.last().map_or_default(|run| run.attrs)
    }

    /// Removes the last `count` cells, which must all be blank (one space byte each).
    fn drop_trailing_blanks(&mut self, count: usize) {
        let len = self.cells.len().saturating_sub(count);
        self.cells.truncate(len);
        self.text.truncate(self.text.len().saturating_sub(count));
        while self.runs.last().is_some_and(|run| run.start >= len) {
            self.runs.pop();
        }
    }

    /// SGR plus text that redraws the last cell, and that cell's width.
    fn redraw_last_cell(&self) -> Option<(String, u8)> {
        let cell = self.cells.last()?;
        let text = if cell.blank {
            " "
        } else {
            self.text.get(self.last_printed_start..)?
        };
        let mut out = String::new();
        sgr::push(&mut out, self.last_attrs());
        out.push_str(text);
        out.push_str("\x1b[m");
        Some((out, cell.width))
    }

    const fn is_blank(&self) -> bool {
        self.cells.is_empty() && self.fill.is_none() && !self.soft_wrapped
    }
}

/// Cursor position before the reflow: `row` indexes the captured rows
/// (scrollback first, then the viewport).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PhysicalCursor {
    pub(crate) row: usize,
    pub(crate) col: u16,
}

/// Where the cursor goes once [`ReflowPlan::replay`] has been processed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CursorPlacement {
    /// The replay already leaves the cursor in place (end of the last line).
    AtEnd,
    /// Move to `col` on the row `rows_above_end` rows above the row the replay ended on,
    /// then process `redraw` (if any).
    ///
    /// `redraw` reprints the last character of a line that ends on the last column, so
    /// the cursor waits after it (pending wrap) instead of sitting on it.
    Moved {
        rows_above_end: usize,
        col: u16,
        redraw: Option<String>,
    },
}

/// Output of [`plan_reflow`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReflowPlan {
    /// Text and SGR sequences to feed into a fresh parser; ends with default attributes.
    pub(crate) replay: String,
    pub(crate) cursor: CursorPlacement,
}

/// Tracks where `vt100` puts the next character while a logical line is printed.
#[derive(Debug, Clone, Copy)]
struct Layout {
    cols: usize,
    row: usize,
    col: usize,
}

impl Layout {
    const fn new(cols: usize) -> Self {
        Self {
            cols,
            row: 0,
            col: 0,
        }
    }

    /// Mirrors `vt100`'s auto-wrap: a character that does not fit starts a new row,
    /// a full row leaves the cursor pending at `cols`.
    const fn advance(&mut self, width: u8) {
        let width = width as usize;
        if self.col + width > self.cols {
            self.row += 1;
            self.col = 0;
        }
        self.col += width;
    }
}

/// Cursor inside one logical line: cells before it, plus empty columns past the text.
#[derive(Debug, Clone, Copy)]
struct LineCursor {
    line: usize,
    cell: usize,
    extra_cols: usize,
}

/// Builds the replay for `rows` at `new_cols` columns and maps `cursor` through it.
pub(crate) fn plan_reflow(
    mut rows: Vec<StyledRow>,
    cursor: PhysicalCursor,
    new_cols: u16,
) -> ReflowPlan {
    let cursor_row = cursor.row.min(rows.len().saturating_sub(1));
    trim_trailing_blank_rows(&mut rows, cursor_row);
    let lines = logical_lines(&rows);
    let cols = usize::from(new_cols.max(1));
    let line_cursor = locate_cursor(&rows, &lines, cursor_row, usize::from(cursor.col));

    let mut replay = String::new();
    let mut line_rows = Vec::with_capacity(lines.len());
    for (idx, line) in lines.iter().enumerate() {
        let rows_in_line = rows.get(line.clone()).unwrap_or_default();
        line_rows.push(replay_line(&mut replay, rows_in_line, cols));
        if idx + 1 < lines.len() {
            replay.push_str("\r\n");
        }
    }

    let cursor = line_cursor.map_or(CursorPlacement::AtEnd, |lc| {
        place_cursor(&rows, &lines, &line_rows, lc, cols)
    });
    ReflowPlan { replay, cursor }
}

/// Drops blank rows below the cursor; keeps rows that end a soft-wrap run.
fn trim_trailing_blank_rows(rows: &mut Vec<StyledRow>, cursor_row: usize) {
    while rows.len() > cursor_row + 1 && rows.last().is_some_and(StyledRow::is_blank) {
        let ends_wrap = rows
            .len()
            .checked_sub(2)
            .and_then(|idx| rows.get(idx))
            .is_some_and(|prev| prev.soft_wrapped);
        if ends_wrap {
            break;
        }
        rows.pop();
    }
}

/// Groups soft-wrapped physical rows into logical lines (ranges of row indices).
fn logical_lines(rows: &[StyledRow]) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (idx, row) in rows.iter().enumerate() {
        if !row.soft_wrapped {
            lines.push(start..idx + 1);
            start = idx + 1;
        }
    }
    if start < rows.len() {
        lines.push(start..rows.len());
    }
    lines
}

/// Finds the logical line and cell the cursor sits on.
fn locate_cursor(
    rows: &[StyledRow],
    lines: &[Range<usize>],
    cursor_row: usize,
    cursor_col: usize,
) -> Option<LineCursor> {
    let line = lines.iter().position(|line| line.contains(&cursor_row))?;
    let range = lines.get(line)?;
    let before: usize = rows
        .get(range.start..cursor_row)?
        .iter()
        .map(|row| row.cells.len())
        .sum();
    let row = rows.get(cursor_row)?;
    let mut start_col = 0;
    let mut cells = 0;
    for cell in &row.cells {
        if start_col >= cursor_col {
            break;
        }
        start_col += usize::from(cell.width);
        cells += 1;
    }
    Some(LineCursor {
        line,
        cell: before + cells,
        extra_cols: cursor_col.saturating_sub(start_col),
    })
}

/// Appends one logical line to `out` and returns how many rows it takes at `cols`.
fn replay_line(out: &mut String, rows: &[StyledRow], cols: usize) -> usize {
    let mut layout = Layout::new(cols);
    let mut current = CellAttrs::default();
    for row in rows {
        for (idx, run) in row.runs.iter().enumerate() {
            let next = row.runs.get(idx + 1);
            let end_cell = next.map_or(row.cells.len(), |next| next.start);
            let byte_end = next.map_or(row.text.len(), |next| next.byte_start);
            let cells = row.cells.get(run.start..end_cell).unwrap_or_default();
            if cells.is_empty() {
                continue;
            }
            if run.attrs != current {
                sgr::push(out, run.attrs);
                current = run.attrs;
            }
            out.push_str(row.text.get(run.byte_start..byte_end).unwrap_or_default());
            for cell in cells {
                layout.advance(cell.width);
            }
        }
    }
    let fill = rows.last().and_then(|row| row.fill);
    if let Some(attrs) = fill
        && layout.col < cols
    {
        if attrs != current {
            sgr::push(out, attrs);
            current = attrs;
        }
        out.push_str("\x1b[K");
    }
    if current != CellAttrs::default() {
        out.push_str("\x1b[m");
    }
    layout.row + 1
}

/// Maps the cursor to its row and column after the replay.
fn place_cursor(
    rows: &[StyledRow],
    lines: &[Range<usize>],
    line_rows: &[usize],
    cursor: LineCursor,
    cols: usize,
) -> CursorPlacement {
    let line_cells: Vec<CellExtent> = lines
        .get(cursor.line)
        .and_then(|range| rows.get(range.clone()))
        .unwrap_or_default()
        .iter()
        .flat_map(|row| row.cells.iter().copied())
        .collect();
    let is_last_line = cursor.line + 1 == lines.len();
    if is_last_line && cursor.cell >= line_cells.len() && cursor.extra_cols == 0 {
        return CursorPlacement::AtEnd;
    }

    let mut layout = Layout::new(cols);
    for cell in line_cells.iter().take(cursor.cell) {
        layout.advance(cell.width);
    }
    let (mut row, mut col) = match line_cells.get(cursor.cell) {
        // The next character decides whether the cursor already sits on the next row.
        Some(next) if layout.col + usize::from(next.width) > cols => (layout.row + 1, 0),
        Some(_) => (layout.row, layout.col),
        None => {
            let target = layout.col + cursor.extra_cols;
            (layout.row + target / cols, target % cols)
        }
    };
    let rows_in_line = line_rows.get(cursor.line).copied().unwrap_or(1);
    let mut redraw = None;
    if row + 1 > rows_in_line {
        // Past the end of the line: stay after its last character.
        row = rows_in_line - 1;
        col = cols - 1;
        for cell in line_cells.iter().skip(cursor.cell) {
            layout.advance(cell.width);
        }
        let last_row = lines
            .get(cursor.line)
            .and_then(|range| rows.get(range.clone()))
            .and_then(|line| line.iter().rev().find(|row| !row.cells.is_empty()));
        if layout.col == cols
            && let Some((text, width)) = last_row.and_then(StyledRow::redraw_last_cell)
        {
            col = cols.saturating_sub(usize::from(width));
            redraw = Some(text);
        }
    }
    let rows_below: usize = line_rows
        .get(cursor.line + 1..)
        .unwrap_or_default()
        .iter()
        .sum();
    CursorPlacement::Moved {
        rows_above_end: rows_in_line - 1 - row + rows_below,
        col: u16::try_from(col.min(cols - 1)).unwrap_or(u16::MAX),
        redraw,
    }
}

#[cfg(test)]
mod tests;
