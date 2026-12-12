//! Clearing the display and the scrollback on our side, without telling the program.

use std::fmt::Write as _;

use super::TerminalEmulator;

impl TerminalEmulator {
    /// Clears the display and the scrollback while the program keeps running undisturbed.
    ///
    /// On the primary screen, the line the cursor is on (with the rows it wraps over: the shell's
    /// prompt and what was typed so far) moves to the top row and the cursor keeps its place in
    /// it. On the alternate screen (full-screen programs) the screen is blanked with the cursor
    /// where it was, so the program's next drawing shows up as usual. The primary screen's
    /// scrollback is dropped in both cases and the view returns to the live output.
    ///
    /// Nothing is sent to the program. Input modes, the window title, the cursor's visibility,
    /// and the pending drawing attributes stay as they were.
    pub fn clear_screen(&mut self) {
        let screen = self.parser.screen_mut();
        screen.set_scrollback(0);
        let pending_attrs = screen.attributes_formatted();
        // Erased cells take the default colors, not the program's current background.
        self.parser.process(b"\x1b[m");
        if self.parser.screen().alternate_screen() {
            // `?47` switches screens without saving or restoring the cursor (unlike `?1049`), so
            // the cursor the program saved for its exit stays untouched.
            self.parser.process(b"\x1b[?47l\x1b[2J");
            self.parser.screen_mut().clear_scrollback();
            self.parser.process(b"\x1b[?47h\x1b[2J");
        } else {
            let keep = self.keep_cursor_line_sequence();
            self.parser.process(keep.as_bytes());
            self.parser.screen_mut().clear_scrollback();
        }
        self.parser.process(pending_attrs.as_bytes());
    }

    /// Escape sequences that move the cursor's logical line to the top row, erase every other
    /// row of the screen, and put the cursor back on its cell of that line.
    fn keep_cursor_line_sequence(&self) -> String {
        let screen = self.parser.screen();
        let rows = screen.size().0.get();
        let (cursor_row, cursor_col) = screen.cursor_position();
        let (first, last) = logical_line_rows(cursor_row, rows, |row| screen.row_wrapped(row));
        let mut ops = String::new();
        if first > 0 {
            // Delete the rows above the line: the line and everything below shift up.
            let _ = write!(ops, "\x1b[H\x1b[{first}M");
        }
        let kept = last - first + 1;
        if kept < rows {
            let _ = write!(ops, "\x1b[{};1H\x1b[J", u32::from(kept) + 1);
        }
        let _ = write!(
            ops,
            "\x1b[{};{}H",
            u32::from(cursor_row - first) + 1,
            u32::from(cursor_col) + 1
        );
        ops
    }
}

/// First and last row of the logical line on `row` in a screen of `rows` rows: the rows above
/// that wrap into it and the rows below it wraps into. `wrapped(r)` tells whether row `r`
/// continues on row `r + 1`.
fn logical_line_rows(row: u16, rows: u16, wrapped: impl Fn(u16) -> bool) -> (u16, u16) {
    let row = row.min(rows.saturating_sub(1));
    let mut first = row;
    while first > 0 && wrapped(first - 1) {
        first -= 1;
    }
    let mut last = row;
    while last + 1 < rows && wrapped(last) {
        last += 1;
    }
    (first, last)
}

#[cfg(test)]
mod tests;
