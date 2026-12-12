use super::*;

use crate::mouse::MouseMode;
use crate::snapshot::{TerminalColor, TerminalRow, TerminalSnapshot};

fn rows(snapshot: &TerminalSnapshot) -> Vec<String> {
    snapshot.rows.iter().map(TerminalRow::plain_text).collect()
}

#[test]
fn logical_line_rows_follow_soft_wraps() {
    let wraps = |row: u16| row == 1 || row == 2;
    assert_eq!(logical_line_rows(0, 5, wraps), (0, 0));
    assert_eq!(logical_line_rows(1, 5, wraps), (1, 3));
    assert_eq!(logical_line_rows(3, 5, wraps), (1, 3));
    assert_eq!(logical_line_rows(4, 5, wraps), (4, 4));
    // The last row never continues past the screen, and rows past it are clamped.
    assert_eq!(logical_line_rows(9, 5, |_| true), (0, 4));
}

#[test]
fn clear_keeps_the_prompt_line_on_top_and_drops_the_scrollback() {
    let mut emu = TerminalEmulator::new(4, 20, 100);
    emu.process(b"one\r\ntwo\r\nthree\r\nfour\r\nfive\r\n$ ls -l");
    emu.set_scrollback(2);
    assert!(emu.snapshot(true, 1).scrollback_len > 0);

    emu.clear_screen();
    let snap = emu.snapshot(true, 2);
    assert_eq!(rows(&snap), ["$ ls -l", "", "", ""]);
    assert_eq!((snap.cursor_row, snap.cursor_col), (0, 7));
    assert_eq!(snap.scrollback_len, 0);
    assert_eq!(snap.scrollback_offset, 0);

    // The shell keeps writing where its cursor is, and later output stays visible.
    emu.process(b"a\r\ntotal 0\r\n$ ");
    let snap = emu.snapshot(true, 3);
    assert_eq!(rows(&snap), ["$ ls -la", "total 0", "$ ", ""]);
}

#[test]
fn clear_keeps_a_wrapped_input_line_and_the_cursor_inside_it() {
    let mut emu = TerminalEmulator::new(4, 10, 100);
    emu.process(b"old\r\nolder\r\n$ 0123456789abc");
    emu.clear_screen();
    let snap = emu.snapshot(true, 1);
    assert_eq!(rows(&snap), ["$ 01234567", "89abc", "", ""]);
    assert_eq!((snap.cursor_row, snap.cursor_col), (1, 5));

    // The cursor moved back into the first row of the input (like Ctrl+A in a long line).
    let mut emu = TerminalEmulator::new(4, 10, 100);
    emu.process(b"old\r\n$ 0123456789abc\x1b[A\x1b[3G");
    emu.clear_screen();
    let snap = emu.snapshot(true, 1);
    assert_eq!(rows(&snap), ["$ 01234567", "89abc", "", ""]);
    assert_eq!((snap.cursor_row, snap.cursor_col), (0, 2));
}

#[test]
fn clear_erases_rows_below_the_cursor_line() {
    let mut emu = TerminalEmulator::new(4, 20, 100);
    emu.process(b"top\r\n$ \r\nleft below\r\nmore\x1b[2;3H");
    emu.clear_screen();
    let snap = emu.snapshot(true, 1);
    assert_eq!(rows(&snap), ["$ ", "", "", ""]);
    assert_eq!((snap.cursor_row, snap.cursor_col), (0, 2));
}

#[test]
fn clear_keeps_title_cursor_visibility_input_modes_and_pending_colors() {
    let mut emu = TerminalEmulator::new(4, 20, 100);
    emu.process(b"\x1b]0;my title\x07\x1b[?2004h\x1b[?25lline\r\n$ \x1b[41m");
    emu.clear_screen();
    let snap = emu.snapshot(true, 1);
    assert_eq!(snap.title, "my title");
    assert!(!snap.cursor_visible);
    assert!(emu.bracketed_paste());
    // Erased rows take the default colors, not the pending red background.
    assert!(snap.rows.iter().skip(1).all(|row| row.spans.is_empty()));

    emu.process(b"X");
    let snap = emu.snapshot(true, 2);
    let painted = snap
        .rows
        .first()
        .and_then(|row| row.spans.iter().find(|span| span.text.contains('X')));
    assert_eq!(painted.map(|span| span.bg), Some(TerminalColor::Indexed(1)));
}

#[test]
fn clear_on_the_alternate_screen_blanks_it_and_keeps_the_program_running() {
    let mut emu = TerminalEmulator::new(4, 20, 100);
    emu.process(b"a\r\nb\r\nc\r\nd\r\ne\r\n$ vim");
    emu.process(b"\x1b[?1049h\x1b[?1002h\x1b[?1006h\x1b[1;1Hfile text\x1b[3;5H");
    let before = emu.input_modes();

    emu.clear_screen();
    let snap = emu.snapshot(true, 1);
    assert!(snap.input_modes.alternate_screen);
    assert_eq!(snap.input_modes, before);
    assert_eq!(snap.input_modes.mouse_mode, MouseMode::ButtonMotion);
    assert!(rows(&snap).iter().all(String::is_empty));
    assert_eq!((snap.cursor_row, snap.cursor_col), (2, 4));

    // The program draws again; on exit the primary screen has no old output or scrollback.
    emu.process(b"redrawn");
    assert_eq!(
        rows(&emu.snapshot(true, 2)).get(2).map(String::as_str),
        Some("    redrawn")
    );
    emu.process(b"\x1b[?1049l");
    let snap = emu.snapshot(true, 3);
    assert!(!snap.input_modes.alternate_screen);
    assert_eq!(snap.scrollback_len, 0);
    assert!(rows(&snap).iter().all(String::is_empty));
    assert_eq!((snap.cursor_row, snap.cursor_col), (3, 5));
}
