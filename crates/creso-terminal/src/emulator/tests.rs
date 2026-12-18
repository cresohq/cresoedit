use super::*;
use crate::snapshot::{TerminalCellPos, TerminalSelectionRange};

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
fn wide_characters_keep_their_emulator_columns() {
    let mut emu = TerminalEmulator::new(3, 20, 50);
    emu.process("日本語 abc\x1b[31me\u{301}x\x1b[0m".as_bytes());
    let snap = emu.snapshot(true, 1);
    let row = snap.rows.first().cloned().unwrap_or_default();

    // Text after the wide glyphs sits on the column the cursor and mouse use.
    let cols: Vec<(&str, usize, usize)> = row
        .spans
        .iter()
        .scan(0, |first_char, span| {
            let start = *first_char;
            *first_char += span.text.chars().count();
            Some(row.cells.cells(&span.text, start).collect::<Vec<_>>())
        })
        .flatten()
        .map(|cell| (cell.text, cell.col, cell.width))
        .collect();
    assert_eq!(cols.first(), Some(&("日", 0, 2)));
    assert_eq!(cols.get(4), Some(&("a", 7, 1)));
    assert_eq!(cols.get(7), Some(&("e\u{301}", 10, 1)));
    assert_eq!(cols.get(8), Some(&("x", 11, 1)));
    assert_eq!(snap.cursor_col, 12);

    // Selection and Find count the same columns.
    let selection =
        TerminalSelectionRange::new(TerminalCellPos::new(0, 3), TerminalCellPos::new(0, 8));
    assert_eq!(snap.selected_text(selection), "本語 ab");
    let text = emu.text(1);
    let hits = crate::search::find_matches(&text.rows, "語 a", true);
    assert_eq!(
        hits.first().map(|hit| (hit.start.col, hit.end.col)),
        Some((4, 8))
    );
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

/// Text, foreground, background, and bold flag of every span on `row_idx`.
fn row_spans(
    snapshot: &TerminalSnapshot,
    row_idx: usize,
) -> Vec<(String, TerminalColor, TerminalColor, bool)> {
    snapshot.rows.get(row_idx).map_or_default(|row| {
        row.spans
            .iter()
            .map(|span| (span.text.clone(), span.fg, span.bg, span.text_style.bold))
            .collect()
    })
}

#[test]
fn width_reflow_keeps_colors_and_hidden_cursor() {
    let mut emu = TerminalEmulator::new(6, 40, 100);
    emu.process(b"\x1b[1;31mERROR\x1b[0m plain\x1b[?25l");
    let before = emu.snapshot(true, 1);
    assert!(!before.cursor_visible);

    emu.resize(6, 41);
    let after = emu.snapshot(true, 2);
    assert_eq!(
        row_spans(&after, 0),
        vec![
            (
                "ERROR".to_owned(),
                TerminalColor::Indexed(1),
                TerminalColor::Default,
                true
            ),
            (
                " plain".to_owned(),
                TerminalColor::Default,
                TerminalColor::Default,
                false
            ),
        ]
    );
    assert!(!after.cursor_visible);
    assert_eq!((after.cursor_row, after.cursor_col), (0, 11));
}

#[test]
fn width_reflow_keeps_cursor_above_last_line_and_pending_background() {
    let mut emu = TerminalEmulator::new(6, 40, 100);
    emu.process(b"line1\r\nline2\r\nline3\x1b[1;3H\x1b[44m");

    emu.resize(6, 41);
    let after = emu.snapshot(true, 1);
    assert_eq!((after.cursor_row, after.cursor_col), (0, 2));

    emu.process(b"X");
    let typed = emu.snapshot(true, 2);
    assert_eq!(row_text(&typed, 0), "liXe1");
    assert_eq!(row_text(&typed, 2), "line3");
    let x_bg = typed
        .rows
        .first()
        .and_then(|row| row.spans.iter().find(|span| span.text == "X"))
        .map(|span| span.bg);
    assert_eq!(x_bg, Some(TerminalColor::Indexed(4)));
}

#[test]
fn width_reflow_maps_cursor_through_soft_wraps() {
    let mut emu = TerminalEmulator::new(4, 20, 100);
    // "X" is the 24th character: row 1, column 3 at 20 columns.
    emu.process(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ\r\nnext\x1b[2;4H");

    emu.resize(4, 10);
    let narrow = emu.snapshot(true, 1);
    assert_eq!(row_text(&narrow, 2), "UVWXYZ");
    assert_eq!(row_text(&narrow, 3), "next");
    assert_eq!((narrow.cursor_row, narrow.cursor_col), (2, 3));

    emu.resize(4, 20);
    let wide = emu.snapshot(true, 2);
    assert_eq!((wide.cursor_row, wide.cursor_col), (1, 3));
}

#[test]
fn width_reflow_keeps_cursor_on_empty_line_below_output() {
    let mut emu = TerminalEmulator::new(6, 20, 100);
    emu.process(b"output\r\n");

    emu.resize(6, 30);
    let after = emu.snapshot(true, 1);
    assert_eq!((after.cursor_row, after.cursor_col), (1, 0));
    emu.process(b"$");
    assert_eq!(row_text(&emu.snapshot(true, 2), 1), "$");
}

#[test]
fn width_reflow_extends_background_filled_rows_to_the_new_width() {
    let mut emu = TerminalEmulator::new(4, 20, 100);
    emu.process(b"\x1b[44m\x1b[Kbar\x1b[m\r\nnext");

    emu.resize(4, 30);
    let after = emu.snapshot(true, 1);
    assert_eq!(row_text(&after, 0).len(), 30);
    assert!(after.rows.first().is_some_and(|row| {
        row.spans
            .iter()
            .all(|span| span.bg == TerminalColor::Indexed(4))
    }));
    assert_eq!(row_text(&after, 1), "next");
}

#[test]
fn width_reflow_keeps_colors_in_scrollback() {
    let mut emu = TerminalEmulator::new(2, 20, 100);
    emu.process(b"\x1b[32mgreen\x1b[m\r\none\r\ntwo");

    emu.resize(2, 30);
    emu.set_scrollback(1);
    let history = emu.snapshot(true, 1);
    assert_eq!(
        row_spans(&history, 0),
        vec![(
            "green".to_owned(),
            TerminalColor::Indexed(2),
            TerminalColor::Default,
            false
        )]
    );
}

#[test]
fn width_reflow_keeps_cursor_after_text_that_ends_on_the_last_column() {
    let mut emu = TerminalEmulator::new(6, 20, 100);
    emu.process(b"ABCDEFGHIJ\r\nnext\x1b[1;11H");

    emu.resize(6, 10);
    emu.process(b"K");
    let after = emu.snapshot(true, 1);
    assert_eq!(row_text(&after, 0), "ABCDEFGHIJ");
    // The cursor waits after "J" (pending wrap), so "K" starts the next row.
    assert_eq!(row_text(&after, 1), "Kext");
}

proptest::proptest! {
    #[test]
    fn narrowing_and_widening_restores_the_styled_screen(
        lines in proptest::collection::vec(
            proptest::collection::vec((0u8..9, "[a-z ]{0,12}"), 0..4),
            1..5,
        ),
        narrow in 10u16..40,
    ) {
        let mut emu = TerminalEmulator::new(30, 20, 100);
        for (idx, segments) in lines.iter().enumerate() {
            if idx > 0 {
                emu.process(b"\r\n");
            }
            for (color, text) in segments {
                let sgr = if *color == 8 { "\x1b[m".to_owned() } else { format!("\x1b[1;3{color}m") };
                emu.process(sgr.as_bytes());
                emu.process(text.as_bytes());
            }
        }
        let before = emu.snapshot(true, 1);

        emu.resize(30, narrow);
        emu.resize(30, 20);
        let after = emu.snapshot(true, 2);
        proptest::prop_assert_eq!(&after.rows, &before.rows);
        proptest::prop_assert_eq!(
            (after.cursor_row, after.cursor_col),
            (before.cursor_row, before.cursor_col)
        );
    }
}
