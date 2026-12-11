use super::{CellAttrs, CursorPlacement, PhysicalCursor, StyledRow, logical_lines, plan_reflow};
use crate::snapshot::TerminalColor;

fn red() -> CellAttrs {
    CellAttrs {
        fg: TerminalColor::Indexed(1),
        ..CellAttrs::default()
    }
}

fn blue_bg() -> CellAttrs {
    CellAttrs {
        bg: TerminalColor::Indexed(4),
        ..CellAttrs::default()
    }
}

/// Builds a row from `(text, attrs)` segments; `_` stands for a blank cell.
fn row(segments: &[(&str, CellAttrs)], soft_wrapped: bool) -> StyledRow {
    let mut row = StyledRow::default();
    for (text, attrs) in segments {
        for ch in text.chars() {
            let contents = ch.to_string();
            let printed = (ch != '_').then_some(contents.as_str());
            row.push_cell(printed, false, *attrs);
        }
    }
    row.soft_wrapped = soft_wrapped;
    row.trim_trailing_blanks();
    row
}

fn plain(text: &str, soft_wrapped: bool) -> StyledRow {
    row(&[(text, CellAttrs::default())], soft_wrapped)
}

const fn cursor(row: usize, col: u16) -> PhysicalCursor {
    PhysicalCursor { row, col }
}

#[test]
fn joins_soft_wrapped_rows_into_one_logical_line() {
    let rows = vec![
        plain("ABCDEFGHIJ", true),
        plain("KLMNOP", false),
        plain("next", false),
        plain("partial", true),
    ];
    assert_eq!(logical_lines(&rows), vec![0..2, 2..3, 3..4]);
}

#[test]
fn replays_text_with_sgr_and_resets_at_line_end() {
    let rows = vec![row(&[("ERR", red()), (" ok", CellAttrs::default())], false)];
    let plan = plan_reflow(rows, cursor(0, 6), 20);
    assert_eq!(plan.replay, "\x1b[0;31mERR\x1b[0m ok");
    assert_eq!(plan.cursor, CursorPlacement::AtEnd);
}

#[test]
fn trims_unstyled_trailing_blanks_but_keeps_styled_gaps() {
    let trimmed = row(&[("ab__", CellAttrs::default())], false);
    let plan = plan_reflow(vec![trimmed], cursor(0, 2), 20);
    assert_eq!(plan.replay, "ab");

    let gap = row(
        &[("a", CellAttrs::default()), ("__", blue_bg()), ("b", red())],
        false,
    );
    let plan = plan_reflow(vec![gap], cursor(0, 4), 20);
    assert_eq!(plan.replay, "a\x1b[0;44m  \x1b[0;31mb\x1b[m");
}

#[test]
fn styled_blanks_at_the_right_edge_become_an_erase_fill() {
    let filled = row(&[("bar", blue_bg()), ("___", blue_bg())], false);
    let plan = plan_reflow(vec![filled, plain("next", false)], cursor(1, 4), 30);
    assert_eq!(plan.replay, "\x1b[0;44mbar\x1b[K\x1b[m\r\nnext");

    // A soft-wrapped row keeps its styled blanks as cells.
    let wrapped = row(&[("ab", blue_bg()), ("__", blue_bg())], true);
    let plan = plan_reflow(vec![wrapped, plain("c", false)], cursor(1, 1), 30);
    assert_eq!(plan.replay, "\x1b[0;44mab  \x1b[0mc");
}

#[test]
fn fill_is_skipped_when_the_line_ends_on_the_last_column() {
    let filled = row(&[("0123456789", blue_bg()), ("__", blue_bg())], false);
    let plan = plan_reflow(vec![filled], cursor(0, 12), 10);
    assert_eq!(plan.replay, "\x1b[0;44m0123456789\x1b[m");
}

#[test]
fn drops_blank_rows_below_the_cursor_only() {
    let rows = vec![plain("out", false), plain("", false), plain("", false)];
    let plan = plan_reflow(rows.clone(), cursor(1, 0), 20);
    assert_eq!(plan.replay, "out\r\n");
    assert_eq!(plan.cursor, CursorPlacement::AtEnd);

    let plan = plan_reflow(rows, cursor(0, 3), 20);
    assert_eq!(plan.replay, "out");
}

#[test]
fn maps_cursor_above_the_last_line() {
    let rows = vec![
        plain("line1", false),
        plain("line2", false),
        plain("line3", false),
    ];
    let plan = plan_reflow(rows, cursor(0, 2), 41);
    assert_eq!(
        plan.cursor,
        CursorPlacement::Moved {
            rows_above_end: 2,
            col: 2,
            redraw: None
        }
    );
}

#[test]
fn maps_cursor_through_rewrapped_lines() {
    let rows = vec![
        plain("ABCDEFGHIJKLMNOPQRST", true),
        plain("UVWXYZ", false),
        plain("next", false),
    ];
    // Cursor on "X" (offset 23) lands on row 2, column 3 at 10 columns.
    let plan = plan_reflow(rows, cursor(1, 3), 10);
    assert_eq!(
        plan.cursor,
        CursorPlacement::Moved {
            rows_above_end: 1,
            col: 3,
            redraw: None
        }
    );
}

#[test]
fn cursor_before_a_wrapping_character_moves_to_the_next_row() {
    let rows = vec![plain("0123456789AB", false), plain("x", false)];
    let plan = plan_reflow(rows, cursor(0, 10), 10);
    assert_eq!(
        plan.cursor,
        CursorPlacement::Moved {
            rows_above_end: 1,
            col: 0,
            redraw: None
        }
    );
}

#[test]
fn cursor_past_the_text_keeps_its_column_or_clamps_to_the_line() {
    let rows = vec![plain("ab", false)];
    let plan = plan_reflow(rows.clone(), cursor(0, 6), 20);
    assert_eq!(
        plan.cursor,
        CursorPlacement::Moved {
            rows_above_end: 0,
            col: 6,
            redraw: None
        }
    );

    // Column 15 does not exist on a 10-column row that only holds "ab".
    let plan = plan_reflow(rows, cursor(0, 15), 10);
    assert_eq!(
        plan.cursor,
        CursorPlacement::Moved {
            rows_above_end: 0,
            col: 9,
            redraw: None
        }
    );
}

#[test]
fn wide_characters_wrap_as_a_unit() {
    let mut wide = StyledRow::default();
    for _ in 0..5 {
        wide.push_cell(Some("a"), false, CellAttrs::default());
    }
    wide.push_cell(Some("界"), true, CellAttrs::default());
    wide.push_cell(Some("b"), false, CellAttrs::default());
    // At 6 columns "界" no longer fits after five cells and starts row 1; the cursor
    // on "b" is at column 2 there.
    let plan = plan_reflow(vec![wide, plain("z", false)], cursor(0, 7), 6);
    assert_eq!(
        plan.cursor,
        CursorPlacement::Moved {
            rows_above_end: 1,
            col: 2,
            redraw: None
        }
    );
}

#[test]
fn cursor_after_text_ending_on_the_last_column_redraws_the_last_character() {
    let rows = vec![
        row(&[("ABCDEFGHI", CellAttrs::default()), ("J", red())], false),
        plain("next", false),
    ];
    let plan = plan_reflow(rows, cursor(0, 10), 10);
    assert_eq!(
        plan.cursor,
        CursorPlacement::Moved {
            rows_above_end: 1,
            col: 9,
            redraw: Some("\x1b[0;31mJ\x1b[m".to_owned())
        }
    );
}
