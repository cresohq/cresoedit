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
fn snapshot_reports_output_including_lines_only_in_scrollback() {
    let mut emu = TerminalEmulator::new(2, 20, 50);
    let empty = emu.snapshot(true, 1);
    assert_eq!(empty.scrollback_len, 0);
    assert!(!empty.has_output());

    // The text scrolls out of the viewport, leaving two blank visible rows.
    emu.process(b"text\r\n\r\n\r\n");
    let scrolled_out = emu.snapshot(true, 2);
    assert_eq!(row_text(&scrolled_out, 0), "");
    assert_eq!(row_text(&scrolled_out, 1), "");
    assert!(scrolled_out.scrollback_len > 0);
    assert!(scrolled_out.has_output());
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

#[test]
fn bracketed_paste_follows_the_program() {
    let mut emu = TerminalEmulator::new(6, 20, 100);
    assert!(!emu.bracketed_paste());
    emu.process(b"\x1b[?2004h");
    assert!(emu.bracketed_paste());
    emu.process(b"\x1b[?2004l");
    assert!(!emu.bracketed_paste());
}

#[test]
fn clear_and_width_reflow_keep_input_modes() {
    let mut emu = TerminalEmulator::new(6, 20, 100);
    emu.process(b"$ \x1b[?2004h");
    emu.clear_screen();
    assert!(emu.bracketed_paste());
    emu.resize(6, 30);
    assert!(emu.bracketed_paste());
    emu.process(b"\x1b[?2004l");
    emu.clear_screen();
    emu.resize(6, 20);
    assert!(!emu.bracketed_paste());
}

#[test]
fn input_modes_follow_the_program() {
    use crate::mouse::{MouseEncoding, MouseMode};

    let mut emu = TerminalEmulator::new(6, 20, 100);
    assert_eq!(emu.input_modes(), TerminalInputModes::default());

    emu.process(b"\x1b[?1049h\x1b[?1h\x1b[?1002h\x1b[?1006h");
    let modes = emu.input_modes();
    assert_eq!(modes.mouse_mode, MouseMode::ButtonMotion);
    assert_eq!(modes.mouse_encoding, MouseEncoding::Sgr);
    assert!(modes.alternate_screen);
    assert!(modes.application_cursor);
    assert_eq!(emu.snapshot(true, 1).input_modes, modes);

    emu.process(b"\x1b[?1003h\x1b[?1005h");
    assert_eq!(emu.input_modes().mouse_mode, MouseMode::AnyMotion);
    assert_eq!(emu.input_modes().mouse_encoding, MouseEncoding::Utf8);
    emu.process(b"\x1b[?1003l\x1b[?9h");
    assert_eq!(emu.input_modes().mouse_mode, MouseMode::Press);
    emu.process(b"\x1b[?9l\x1b[?1000h");
    assert_eq!(emu.input_modes().mouse_mode, MouseMode::PressRelease);

    emu.clear_screen();
    assert_eq!(emu.input_modes().mouse_mode, MouseMode::PressRelease);

    emu.process(b"\x1b[?1000l\x1b[?1049l");
    let modes = emu.input_modes();
    assert_eq!(modes.mouse_mode, MouseMode::Off);
    assert!(!modes.alternate_screen);
}
