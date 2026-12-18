//! Pure-Rust VT100 terminal emulator state machine backed by `vt100::Parser`.

use std::fmt;
use std::num::NonZeroU16;

mod clear;
mod queries;

use crate::cells::CellLayout;
use crate::mouse::{MouseEncoding, MouseMode, TerminalInputModes};
use crate::reflow::{
    CellAttrs, CursorPlacement, PhysicalCursor, PhysicalRow, StyledRow, plan_reflow,
};
use crate::search::{TerminalText, TextRow};
use crate::snapshot::{
    TerminalColor, TerminalRow, TerminalSnapshot, TerminalSpan, TerminalTextStyle,
};

/// Minimum viewport rows supported by the emulator and PTY.
pub(crate) const MIN_ROWS: u16 = 2;
/// Minimum viewport columns supported by the emulator and PTY.
pub(crate) const MIN_COLS: u16 = 10;

/// Converts a clamped dimension into [`NonZeroU16`] for the `vt100` 0.18 API.
fn nonzero_dim(value: u16, min: u16) -> NonZeroU16 {
    NonZeroU16::new(value.max(min)).unwrap_or(NonZeroU16::MIN)
}

/// Captures OSC window-title updates (moved off `Screen` in `vt100` 0.18) and the replies to
/// terminal status queries.
#[derive(Debug, Default)]
struct TerminalCallbacks {
    title: String,
    /// `true` only while [`TerminalEmulator::process_pty_output`] feeds real program output, so
    /// sequences the emulator replays itself (reflow, clear, status lines) never answer.
    answer_queries: bool,
    /// Replies to status queries in the order the queries appeared in the output.
    replies: Vec<u8>,
}

impl vt100::Callbacks for TerminalCallbacks {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.title = String::from_utf8_lossy(title).into_owned();
    }

    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        if !self.answer_queries {
            return;
        }
        if let Some(reply) = queries::csi_reply(screen, i1, i2, params, c) {
            self.replies.extend_from_slice(reply.as_bytes());
        }
    }
}

/// Style tuple extracted from a `vt100::Cell` for span coalescing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CellStyle {
    fg: TerminalColor,
    bg: TerminalColor,
    text_style: TerminalTextStyle,
    inverse: bool,
}

impl CellStyle {
    fn from_cell(cell: &vt100::Cell) -> Self {
        Self {
            fg: convert_color(cell.fgcolor()),
            bg: convert_color(cell.bgcolor()),
            text_style: TerminalTextStyle {
                bold: cell.bold(),
                italic: cell.italic(),
                underline: cell.underline(),
            },
            inverse: cell.inverse(),
        }
    }

    /// Returns `true` if rendering a blank space with this style produces a visible mark
    /// (such as a colored background, inverse block, or underline).
    const fn has_visible_blank(self) -> bool {
        !matches!(self.bg, TerminalColor::Default) || self.inverse || self.text_style.underline
    }
}

/// Pure, PTY-free VT100 terminal emulator suitable for deterministic unit testing
/// and driving from a background PTY reader thread.
pub struct TerminalEmulator {
    parser: vt100::Parser<TerminalCallbacks>,
    scrollback_len: usize,
}

impl fmt::Debug for TerminalEmulator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (rows, cols) = self.parser.screen().size();
        f.debug_struct("TerminalEmulator")
            .field("rows", &rows.get())
            .field("cols", &cols.get())
            .field("scrollback_len", &self.scrollback_len)
            .field("scrollback_offset", &self.parser.screen().scrollback())
            .finish()
    }
}

impl TerminalEmulator {
    /// Creates a new VT100 emulator with the given grid dimensions and scrollback capacity.
    ///
    /// Dimensions smaller than `2x10` are clamped to `2x10`.
    pub fn new(rows: u16, cols: u16, scrollback_len: usize) -> Self {
        let rows = nonzero_dim(rows, MIN_ROWS);
        let cols = nonzero_dim(cols, MIN_COLS);
        Self {
            parser: vt100::Parser::new_with_callbacks(
                rows,
                cols,
                scrollback_len,
                TerminalCallbacks::default(),
            ),
            scrollback_len,
        }
    }

    /// Feeds bytes (including ANSI/VT100 escape sequences) into the emulator without answering
    /// terminal queries in them, for output the program did not send (such as status lines).
    pub fn process(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
    }

    /// Feeds raw output of the program on the PTY into the emulator and returns the replies to
    /// the terminal status queries in it (cursor position, device status and attributes), in
    /// the order the queries appeared.
    ///
    /// The caller writes the replies back to the program's input. Output without queries
    /// returns an empty `Vec` (no allocation).
    pub fn process_pty_output(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.parser.callbacks_mut().answer_queries = true;
        self.parser.process(bytes);
        let callbacks = self.parser.callbacks_mut();
        callbacks.answer_queries = false;
        std::mem::take(&mut callbacks.replies)
    }

    /// Resizes the terminal grid, clamping to at least `2x10`.
    ///
    /// When shrinking with the cursor on the bottom row, lines above the cursor are pushed
    /// into scrollback (vt100 0.18+) instead of being discarded.
    ///
    /// When the column count changes on the primary screen, soft-wrapped lines are reflowed
    /// at the new width so narrowing and then widening the panel does not permanently truncate
    /// text (`vt100` itself only pads/truncates rows).
    pub fn resize(&mut self, rows: u16, cols: u16) {
        let rows = nonzero_dim(rows, MIN_ROWS);
        let cols = nonzero_dim(cols, MIN_COLS);
        let (cur_rows, cur_cols) = self.parser.screen().size();
        if rows == cur_rows && cols == cur_cols {
            return;
        }
        if cols != cur_cols && !self.parser.screen().alternate_screen() {
            self.reflow_primary_screen(rows, cols);
            return;
        }
        self.parser.set_size(rows, cols);
    }

    /// Captures primary-screen history with cell attributes, rebuilds the parser at
    /// `rows`×`cols`, and replays logical lines so soft wraps adapt to the new width.
    ///
    /// Colors and text attributes of every cell, the cursor position (mapped through the
    /// reflow), cursor visibility, and the pending drawing attributes survive the rebuild.
    fn reflow_primary_screen(&mut self, rows: NonZeroU16, cols: NonZeroU16) {
        let screen = self.parser.screen();
        let input_modes = screen.input_mode_formatted();
        let pending_attrs = screen.attributes_formatted();
        let hide_cursor = screen.hide_cursor();
        let (cursor_row, cursor_col) = screen.cursor_position();
        let cursor = PhysicalCursor {
            row: screen.scrollback_len() + usize::from(cursor_row),
            col: cursor_col,
        };
        let title = self.parser.callbacks().title.clone();
        let plan = plan_reflow(self.capture_rows(read_styled_row), cursor, cols.get());

        self.parser = vt100::Parser::new_with_callbacks(
            rows,
            cols,
            self.scrollback_len,
            TerminalCallbacks {
                title,
                ..TerminalCallbacks::default()
            },
        );
        self.parser.process(input_modes.as_bytes());
        self.parser.process(plan.replay.as_bytes());
        if let CursorPlacement::Moved {
            rows_above_end,
            col,
            redraw,
        } = plan.cursor
        {
            let (end_row, _) = self.parser.screen().cursor_position();
            let above = u16::try_from(rows_above_end).unwrap_or(u16::MAX);
            let row = end_row.saturating_sub(above);
            let cup = format!("\x1b[{};{}H", u32::from(row) + 1, u32::from(col) + 1);
            self.parser.process(cup.as_bytes());
            if let Some(redraw) = redraw {
                self.parser.process(redraw.as_bytes());
            }
        }
        self.parser.process(pending_attrs.as_bytes());
        if hide_cursor {
            self.parser.process(b"\x1b[?25l");
        }
    }

    /// Walks scrollback (oldest first) then the live viewport and reads every physical row
    /// with `read_row` via the public `vt100` screen API. The scroll position is restored.
    fn capture_rows<R>(&mut self, read_row: fn(&vt100::Screen, u16, u16) -> R) -> Vec<R> {
        let screen = self.parser.screen_mut();
        let scrollback_len = screen.scrollback_len();
        let (num_rows_nz, num_cols_nz) = screen.size();
        let num_rows = num_rows_nz.get();
        let num_cols = num_cols_nz.get();
        let saved_offset = screen.scrollback();

        let mut rows = Vec::with_capacity(scrollback_len.saturating_add(usize::from(num_rows)));

        let mut remaining = scrollback_len;
        while remaining > 0 {
            screen.set_scrollback(remaining);
            let take = usize::from(num_rows).min(remaining);
            for row_idx in 0..take {
                let row_u16 = u16::try_from(row_idx).unwrap_or(u16::MAX);
                rows.push(read_row(screen, row_u16, num_cols));
            }
            remaining -= take;
        }

        screen.set_scrollback(0);
        for row_idx in 0..num_rows {
            rows.push(read_row(screen, row_idx, num_cols));
        }

        screen.set_scrollback(saved_offset);
        rows
    }

    /// Plain text of the scrollback and the live viewport, for Find (see [`crate::search`]).
    ///
    /// The scroll position is left as it was.
    pub fn text(&mut self, revision: u64) -> TerminalText {
        let rows = self
            .capture_rows(read_physical_row)
            .into_iter()
            .map(|row| TextRow {
                text: row.text,
                soft_wrapped: row.soft_wrapped,
                cells: row.cells,
            })
            .collect();
        let screen = self.parser.screen();
        TerminalText {
            rows,
            scrollback_len: screen.scrollback_len(),
            num_rows: screen.size().0.get(),
            revision,
        }
    }

    /// Sets the scrollback offset in lines above the live bottom (`0` = live output).
    pub fn set_scrollback(&mut self, offset: usize) {
        self.parser.screen_mut().set_scrollback(offset);
    }

    /// Returns the current scrollback offset in lines (`0` = live output).
    pub fn scrollback(&self) -> usize {
        self.parser.screen().scrollback()
    }

    /// Returns `true` while the program has bracketed paste mode on (`CSI ?2004h`).
    pub fn bracketed_paste(&self) -> bool {
        self.parser.screen().bracketed_paste()
    }

    /// Mouse reporting, alternate screen, and cursor-key mode the program has set.
    pub fn input_modes(&self) -> TerminalInputModes {
        let screen = self.parser.screen();
        TerminalInputModes {
            mouse_mode: match screen.mouse_protocol_mode() {
                vt100::MouseProtocolMode::None => MouseMode::Off,
                vt100::MouseProtocolMode::Press => MouseMode::Press,
                vt100::MouseProtocolMode::PressRelease => MouseMode::PressRelease,
                vt100::MouseProtocolMode::ButtonMotion => MouseMode::ButtonMotion,
                vt100::MouseProtocolMode::AnyMotion => MouseMode::AnyMotion,
            },
            mouse_encoding: match screen.mouse_protocol_encoding() {
                vt100::MouseProtocolEncoding::Default => MouseEncoding::Default,
                vt100::MouseProtocolEncoding::Utf8 => MouseEncoding::Utf8,
                vt100::MouseProtocolEncoding::Sgr => MouseEncoding::Sgr,
            },
            alternate_screen: screen.alternate_screen(),
            application_cursor: screen.application_cursor(),
        }
    }

    /// Builds an immutable [`TerminalSnapshot`] of the current viewport with coalesced styled spans.
    pub fn snapshot(&self, is_alive: bool, revision: u64) -> TerminalSnapshot {
        let screen = self.parser.screen();
        let (num_rows_nz, num_cols_nz) = screen.size();
        let num_rows = num_rows_nz.get();
        let num_cols = num_cols_nz.get();
        let (cursor_row, cursor_col) = screen.cursor_position();
        let scrollback_offset = screen.scrollback();
        let cursor_visible = !screen.hide_cursor() && scrollback_offset == 0;

        let mut rows = Vec::with_capacity(usize::from(num_rows));
        for row_idx in 0..num_rows {
            rows.push(build_row(screen, row_idx, num_cols));
        }

        TerminalSnapshot {
            rows,
            num_rows,
            num_cols,
            cursor_row,
            cursor_col,
            cursor_visible,
            title: self.parser.callbacks().title.clone(),
            scrollback_offset,
            scrollback_len: screen.scrollback_len(),
            input_modes: self.input_modes(),
            is_alive,
            revision,
        }
    }
}

/// Converts a `vt100::Color` into a [`TerminalColor`].
const fn convert_color(color: vt100::Color) -> TerminalColor {
    match color {
        vt100::Color::Default => TerminalColor::Default,
        vt100::Color::Idx(idx) => TerminalColor::Indexed(idx),
        vt100::Color::Rgb(r, g, b) => TerminalColor::Rgb(r, g, b),
    }
}

/// Reads one visible row as plain text plus its soft-wrap flag for width reflow.
fn read_physical_row(screen: &vt100::Screen, row_idx: u16, num_cols: u16) -> PhysicalRow {
    let mut text = String::new();
    let mut cells = CellLayout::default();
    let mut chars = 0usize;
    let mut end = 0usize;
    for col_idx in 0..num_cols {
        let Some(cell) = screen.cell(row_idx, col_idx) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        if cell.has_contents() {
            chars += push_cell_text(&mut text, &mut cells, chars, cell, cell.contents());
            end = text.len();
        } else {
            // Preserve gaps between glyphs; trailing empty cells are trimmed below.
            chars += push_cell_text(&mut text, &mut cells, chars, cell, " ");
        }
    }
    text.truncate(end);
    PhysicalRow {
        text,
        soft_wrapped: screen.row_wrapped(row_idx),
        cells,
    }
}

/// Appends one cell's text and records its width; returns the `char`s it added.
fn push_cell_text(
    text: &mut String,
    cells: &mut CellLayout,
    first_char: usize,
    cell: &vt100::Cell,
    piece: &str,
) -> usize {
    let chars = if piece.is_ascii() {
        piece.len()
    } else {
        piece.chars().count()
    };
    cells.push_cell(first_char, chars, if cell.is_wide() { 2 } else { 1 });
    text.push_str(piece);
    chars
}

/// Reads one visible row with each cell's attributes for width reflow.
fn read_styled_row(screen: &vt100::Screen, row_idx: u16, num_cols: u16) -> StyledRow {
    let mut row = StyledRow::default();
    for col_idx in 0..num_cols {
        let Some(cell) = screen.cell(row_idx, col_idx) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let contents = cell.has_contents().then(|| cell.contents());
        row.push_cell(contents, cell.is_wide(), cell_attrs(cell));
    }
    row.soft_wrapped = screen.row_wrapped(row_idx);
    row.trim_trailing_blanks();
    row
}

/// Converts the drawing attributes of a `vt100::Cell` for the reflow replay.
fn cell_attrs(cell: &vt100::Cell) -> CellAttrs {
    CellAttrs {
        fg: convert_color(cell.fgcolor()),
        bg: convert_color(cell.bgcolor()),
        bold: cell.bold(),
        dim: cell.dim(),
        italic: cell.italic(),
        underline: cell.underline(),
        inverse: cell.inverse(),
    }
}

/// Builds a single coalesced [`TerminalRow`] from a `vt100::Screen`.
///
/// Trailing untouched cells with default styling are omitted to keep rendering lightweight,
/// while preserving intermediate spaces, wide characters, and any styled blank cells
/// (background color, inverse video, or underline).
fn build_row(screen: &vt100::Screen, row_idx: u16, num_cols: u16) -> TerminalRow {
    let Some(last_visible_col) = find_last_visible_col(screen, row_idx, num_cols) else {
        return TerminalRow::default();
    };

    let mut spans: Vec<TerminalSpan> = Vec::new();
    let mut cells = CellLayout::default();
    let mut chars = 0usize;
    let mut current_style: Option<CellStyle> = None;

    for col_idx in 0..=last_visible_col {
        let Some(cell) = screen.cell(row_idx, col_idx) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }

        let style = CellStyle::from_cell(cell);
        let text_piece = if cell.has_contents() {
            cell.contents()
        } else {
            " "
        };

        if current_style == Some(style)
            && let Some(last_span) = spans.last_mut()
        {
            chars += push_cell_text(&mut last_span.text, &mut cells, chars, cell, text_piece);
            continue;
        }

        current_style = Some(style);
        let mut text = String::new();
        chars += push_cell_text(&mut text, &mut cells, chars, cell, text_piece);
        spans.push(TerminalSpan {
            text,
            fg: style.fg,
            bg: style.bg,
            text_style: style.text_style,
            inverse: style.inverse,
        });
    }

    TerminalRow { spans, cells }
}

/// Finds the rightmost column index containing either non-empty text or visible blank styling.
fn find_last_visible_col(screen: &vt100::Screen, row_idx: u16, num_cols: u16) -> Option<u16> {
    for col_idx in (0..num_cols).rev() {
        let Some(cell) = screen.cell(row_idx, col_idx) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let style = CellStyle::from_cell(cell);
        if cell.has_contents() || style.has_visible_blank() {
            return Some(col_idx);
        }
    }
    None
}

#[cfg(test)]
mod tests;
