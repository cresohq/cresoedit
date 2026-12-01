//! Pure-Rust VT100 terminal emulator state machine backed by `vt100::Parser`.

use std::fmt;
use std::num::NonZeroU16;

use crate::reflow::{PhysicalRow, logical_lines, trim_trailing_blank_rows};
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

/// Captures OSC window-title updates (moved off `Screen` in `vt100` 0.18).
#[derive(Debug, Default)]
struct TerminalCallbacks {
    title: String,
}

impl vt100::Callbacks for TerminalCallbacks {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.title = String::from_utf8_lossy(title).into_owned();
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

    /// Feeds raw PTY output bytes (including ANSI/VT100 escape sequences) into the emulator.
    pub fn process(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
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

    /// Captures primary-screen history, rebuilds the parser at `rows`×`cols`, and replays
    /// logical lines so soft wraps adapt to the new width.
    fn reflow_primary_screen(&mut self, rows: NonZeroU16, cols: NonZeroU16) {
        let physical = trim_trailing_blank_rows(self.capture_physical_rows());
        let lines = logical_lines(&physical);
        let title = self.parser.callbacks().title.clone();
        self.parser = vt100::Parser::new_with_callbacks(
            rows,
            cols,
            self.scrollback_len,
            TerminalCallbacks { title },
        );
        for (idx, line) in lines.iter().enumerate() {
            if !line.is_empty() {
                self.parser.process(line.as_bytes());
            }
            if idx + 1 < lines.len() {
                self.parser.process(b"\r\n");
            }
        }
    }

    /// Walks scrollback (oldest first) then the live viewport, collecting plain text rows
    /// and soft-wrap flags via the public `vt100` screen API.
    fn capture_physical_rows(&mut self) -> Vec<PhysicalRow> {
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
                rows.push(read_physical_row(screen, row_u16, num_cols));
            }
            remaining -= take;
        }

        screen.set_scrollback(0);
        for row_idx in 0..num_rows {
            rows.push(read_physical_row(screen, row_idx, num_cols));
        }

        screen.set_scrollback(saved_offset);
        rows
    }

    /// Sets the scrollback offset in lines above the live bottom (`0` = live output).
    pub fn set_scrollback(&mut self, offset: usize) {
        self.parser.screen_mut().set_scrollback(offset);
    }

    /// Returns the current scrollback offset in lines (`0` = live output).
    pub fn scrollback(&self) -> usize {
        self.parser.screen().scrollback()
    }

    /// Resets the emulator screen, cursor, and scrollback cleanly while preserving grid size.
    pub fn clear_screen(&mut self) {
        let (rows, cols) = self.parser.screen().size();
        self.parser = vt100::Parser::new_with_callbacks(
            rows,
            cols,
            self.scrollback_len,
            TerminalCallbacks::default(),
        );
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
    let mut end = 0usize;
    for col_idx in 0..num_cols {
        let Some(cell) = screen.cell(row_idx, col_idx) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        if cell.has_contents() {
            text.push_str(cell.contents());
            end = text.len();
        } else {
            // Preserve gaps between glyphs; trailing empty cells are trimmed below.
            text.push(' ');
        }
    }
    text.truncate(end);
    PhysicalRow {
        text,
        soft_wrapped: screen.row_wrapped(row_idx),
    }
}

/// Builds a single coalesced [`TerminalRow`] from a `vt100::Screen`.
///
/// Trailing untouched cells with default styling are omitted to keep rendering lightweight,
/// while preserving intermediate spaces, wide characters, and any styled blank cells
/// (background color, inverse video, or underline).
fn build_row(screen: &vt100::Screen, row_idx: u16, num_cols: u16) -> TerminalRow {
    let Some(last_visible_col) = find_last_visible_col(screen, row_idx, num_cols) else {
        return TerminalRow { spans: Vec::new() };
    };

    let mut spans: Vec<TerminalSpan> = Vec::new();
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
            last_span.text.push_str(text_piece);
            continue;
        }

        current_style = Some(style);
        spans.push(TerminalSpan {
            text: text_piece.to_owned(),
            fg: style.fg,
            bg: style.bg,
            text_style: style.text_style,
            inverse: style.inverse,
        });
    }

    TerminalRow { spans }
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
mod tests {
    use super::*;

    fn row_text(snapshot: &TerminalSnapshot, row_idx: usize) -> String {
        snapshot.rows.get(row_idx).map_or_default(|row| {
            row.spans
                .iter()
                .map(|span| span.text.as_str())
                .collect::<String>()
        })
    }

    #[test]
    fn plain_text_and_multiline_output() {
        let mut emu = TerminalEmulator::new(6, 20, 100);
        emu.process(b"hello world\r\nsecond line");

        let snap = emu.snapshot(true, 42);
        assert_eq!(snap.num_rows, 6);
        assert_eq!(snap.num_cols, 20);
        assert!(snap.is_alive);
        assert_eq!(snap.revision, 42);
        assert_eq!(row_text(&snap, 0), "hello world");
        assert_eq!(row_text(&snap, 1), "second line");
        assert_eq!(row_text(&snap, 2), "");
        assert_eq!(snap.cursor_row, 1);
        assert_eq!(snap.cursor_col, 11);
        assert!(snap.cursor_visible);
    }

    #[test]
    fn ansi_sgr_colors_and_attributes_coalesce_spans() -> Result<(), Box<dyn std::error::Error>> {
        let mut emu = TerminalEmulator::new(4, 40, 100);
        // Red bold "ERR", reset, space, RGB fg + 256-color bg italic underline "ok", inverse "INV"
        emu.process(b"\x1b[1;31mERR\x1b[0m \x1b[3;4;38;2;12;34;56;48;5;235mok\x1b[0;7mINV\x1b[0m");

        let snap = emu.snapshot(true, 1);
        let row0 = snap.rows.first().ok_or("missing row 0")?;

        assert_eq!(row0.spans.len(), 4);

        let span0 = row0.spans.first().ok_or("missing span 0")?;
        assert_eq!(span0.text, "ERR");
        assert_eq!(span0.fg, TerminalColor::Indexed(1));
        assert_eq!(span0.bg, TerminalColor::Default);
        assert!(span0.text_style.bold);
        assert!(!span0.text_style.italic);
        assert!(!span0.text_style.underline);
        assert!(!span0.inverse);

        let span1 = row0.spans.get(1).ok_or("missing span 1")?;
        assert_eq!(span1.text, " ");
        assert_eq!(span1.fg, TerminalColor::Default);
        assert_eq!(span1.bg, TerminalColor::Default);
        assert!(!span1.text_style.bold);

        let span2 = row0.spans.get(2).ok_or("missing span 2")?;
        assert_eq!(span2.text, "ok");
        assert_eq!(span2.fg, TerminalColor::Rgb(12, 34, 56));
        assert_eq!(span2.bg, TerminalColor::Indexed(235));
        assert!(span2.text_style.italic);
        assert!(span2.text_style.underline);
        assert!(!span2.inverse);

        let span3 = row0.spans.get(3).ok_or("missing span 3")?;
        assert_eq!(span3.text, "INV");
        assert_eq!(span3.fg, TerminalColor::Default);
        assert_eq!(span3.bg, TerminalColor::Default);
        assert!(span3.inverse);

        Ok(())
    }

    #[test]
    fn cursor_movement_visibility_and_osc_title() {
        let mut emu = TerminalEmulator::new(5, 20, 100);
        // Set title, place text at row 3 col 6 (1-based), hide cursor.
        emu.process(b"\x1b]0;CresoTerm\x07\x1b[3;6HXY\x1b[?25l");

        let snap = emu.snapshot(true, 2);
        assert_eq!(snap.title, "CresoTerm");
        assert_eq!(row_text(&snap, 2), "     XY");
        assert_eq!(snap.cursor_row, 2);
        assert_eq!(snap.cursor_col, 7);
        assert!(!snap.cursor_visible);

        // Show cursor again.
        emu.process(b"\x1b[?25h");
        let snap2 = emu.snapshot(true, 3);
        assert!(snap2.cursor_visible);
    }

    #[test]
    fn line_wrapping_across_columns() {
        let mut emu = TerminalEmulator::new(4, 10, 100);
        emu.process(b"0123456789ABCDEF");

        let snap = emu.snapshot(true, 1);
        assert_eq!(row_text(&snap, 0), "0123456789");
        assert_eq!(row_text(&snap, 1), "ABCDEF");
        assert_eq!(snap.cursor_row, 1);
        assert_eq!(snap.cursor_col, 6);
    }

    #[test]
    fn clear_screen_resets_content_cursor_and_scrollback() {
        let mut emu = TerminalEmulator::new(3, 15, 50);
        emu.process(b"line1\r\nline2\r\nline3\r\nline4\r\nline5");
        emu.set_scrollback(2);
        assert_eq!(emu.scrollback(), 2);

        emu.clear_screen();
        let snap = emu.snapshot(true, 9);
        assert_eq!(snap.num_rows, 3);
        assert_eq!(snap.num_cols, 15);
        assert_eq!(snap.cursor_row, 0);
        assert_eq!(snap.cursor_col, 0);
        assert_eq!(snap.scrollback_offset, 0);
        assert!(snap.rows.iter().all(|row| row.spans.is_empty()));
    }

    #[test]
    fn resize_updates_dimensions_and_clamps_minimums() {
        let mut emu = TerminalEmulator::new(1, 3, 50);
        let initial = emu.snapshot(true, 1);
        assert_eq!(initial.num_rows, MIN_ROWS);
        assert_eq!(initial.num_cols, MIN_COLS);

        emu.resize(12, 60);
        let resized = emu.snapshot(true, 2);
        assert_eq!(resized.num_rows, 12);
        assert_eq!(resized.num_cols, 60);

        emu.resize(0, 0);
        let clamped = emu.snapshot(true, 3);
        assert_eq!(clamped.num_rows, MIN_ROWS);
        assert_eq!(clamped.num_cols, MIN_COLS);
    }

    #[test]
    fn narrowing_then_widening_reflows_soft_wrapped_text() {
        let mut emu = TerminalEmulator::new(4, 20, 100);
        emu.process(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123");
        let wide = emu.snapshot(true, 1);
        assert_eq!(row_text(&wide, 0), "ABCDEFGHIJKLMNOPQRST");
        assert_eq!(row_text(&wide, 1), "UVWXYZ0123");

        emu.resize(6, 10);
        let narrow = emu.snapshot(true, 2);
        assert_eq!(narrow.num_cols, 10);
        assert_eq!(row_text(&narrow, 0), "ABCDEFGHIJ");
        assert_eq!(row_text(&narrow, 1), "KLMNOPQRST");
        assert_eq!(row_text(&narrow, 2), "UVWXYZ0123");

        emu.resize(4, 20);
        let restored = emu.snapshot(true, 3);
        assert_eq!(restored.num_cols, 20);
        assert_eq!(row_text(&restored, 0), "ABCDEFGHIJKLMNOPQRST");
        assert_eq!(row_text(&restored, 1), "UVWXYZ0123");
    }

    #[test]
    fn width_reflow_preserves_hard_newlines_and_scrollback() {
        let mut emu = TerminalEmulator::new(3, 20, 50);
        emu.process(b"one-long-line\r\ntwo\r\nthree-long!\r\nfour");
        // MIN_COLS is 10, so shrink to the minimum supported width.
        emu.resize(3, 10);
        let narrow = emu.snapshot(true, 1);
        assert_eq!(narrow.num_cols, 10);

        emu.resize(3, 20);
        let wide = emu.snapshot(true, 2);
        assert_eq!(row_text(&wide, 0), "two");
        assert_eq!(row_text(&wide, 1), "three-long!");
        assert_eq!(row_text(&wide, 2), "four");

        emu.set_scrollback(1);
        let history = emu.snapshot(true, 3);
        assert_eq!(row_text(&history, 0), "one-long-line");
    }

    #[test]
    fn shrinking_height_pushes_lines_above_prompt_into_scrollback() {
        // Fill a tall viewport ending with a prompt on the bottom row (cursor at bottom).
        let mut emu = TerminalEmulator::new(6, 20, 100);
        emu.process(b"line-1\r\nline-2\r\nline-3\r\nline-4\r\nline-5\r\nprompt>");
        let before = emu.snapshot(true, 1);
        assert_eq!(before.cursor_row, 5);
        assert_eq!(row_text(&before, 5), "prompt>");

        // Dragging the panel shorter must keep the prompt and move upper lines to scrollback,
        // not delete them (vt100 0.15 truncated the grid from the bottom).
        emu.resize(3, 20);
        let live = emu.snapshot(true, 2);
        assert_eq!(live.num_rows, 3);
        assert_eq!(row_text(&live, 2), "prompt>");
        assert_eq!(row_text(&live, 0), "line-4");
        assert_eq!(row_text(&live, 1), "line-5");

        emu.set_scrollback(3);
        let history = emu.snapshot(true, 3);
        assert_eq!(history.scrollback_offset, 3);
        assert_eq!(row_text(&history, 0), "line-1");
        assert_eq!(row_text(&history, 1), "line-2");
        assert_eq!(row_text(&history, 2), "line-3");
    }

    #[test]
    fn scrollback_views_history_and_hides_cursor() {
        let mut emu = TerminalEmulator::new(2, 20, 50);
        emu.process(b"row-1\r\nrow-2\r\nrow-3\r\nrow-4");

        let live = emu.snapshot(true, 1);
        assert_eq!(live.scrollback_offset, 0);
        assert!(live.cursor_visible);
        assert_eq!(row_text(&live, 0), "row-3");
        assert_eq!(row_text(&live, 1), "row-4");

        emu.set_scrollback(2);
        let scrolled = emu.snapshot(true, 2);
        assert_eq!(scrolled.scrollback_offset, 2);
        assert!(!scrolled.cursor_visible);
        assert_eq!(row_text(&scrolled, 0), "row-1");
        assert_eq!(row_text(&scrolled, 1), "row-2");
    }

    #[test]
    fn wide_unicode_characters_render_without_duplicate_continuation_cells() {
        let mut emu = TerminalEmulator::new(3, 20, 50);
        emu.process("A日本B🚀C".as_bytes());

        let snap = emu.snapshot(true, 1);
        assert_eq!(row_text(&snap, 0), "A日本B🚀C");
        // Width: A(1) + 日(2) + 本(2) + B(1) + 🚀(2) + C(1) = 9 columns
        assert_eq!(snap.cursor_col, 9);
    }

    #[test]
    fn trailing_colored_background_and_inverse_blanks_are_preserved()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut emu = TerminalEmulator::new(2, 12, 50);
        // Set blue background, write "HI", then clear to end of line (`\x1b[K`) so trailing
        // cells inherit the blue background color.
        emu.process(b"\x1b[44mHI\x1b[K");

        let snap = emu.snapshot(true, 1);
        let row0 = snap.rows.first().ok_or("missing row 0")?;
        assert_eq!(row0.spans.len(), 1);
        let span = row0.spans.first().ok_or("missing span 0")?;
        assert_eq!(span.bg, TerminalColor::Indexed(4));
        assert_eq!(span.text.len(), 12);
        assert!(span.text.starts_with("HI"));

        Ok(())
    }

    #[test]
    fn underline_and_inverse_split_spans_and_keep_styled_blanks()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut emu = TerminalEmulator::new(2, 12, 50);
        emu.process(b"A\x1b[4m  \x1b[0;7m  \x1b[0m");

        let snapshot = emu.snapshot(true, 1);
        let row = snapshot.rows.first().ok_or("missing first row")?;
        let [plain, underlined, inverse] = row.spans.as_slice() else {
            return Err("expected separate spans for plain, underlined, and inverse cells".into());
        };
        assert_eq!(plain.text, "A");
        assert_eq!(underlined.text, "  ");
        assert!(underlined.text_style.underline);
        assert_eq!(inverse.text, "  ");
        assert!(!inverse.text_style.underline);
        assert!(inverse.inverse);
        Ok(())
    }

    #[test]
    fn debug_impl_formats_emulator_state() {
        let emu = TerminalEmulator::new(10, 40, 200);
        let formatted = format!("{emu:?}");
        assert!(formatted.contains("TerminalEmulator"));
        assert!(formatted.contains("rows: 10"));
        assert!(formatted.contains("cols: 40"));
    }
}
