use super::{
    TerminalCellPos, TerminalColor, TerminalRow, TerminalSelectionRange, TerminalSnapshot,
    TerminalSpan, TerminalTextStyle,
};

fn span(text: &str) -> TerminalSpan {
    TerminalSpan {
        text: text.to_owned(),
        fg: TerminalColor::Default,
        bg: TerminalColor::Default,
        text_style: TerminalTextStyle::default(),
        inverse: false,
    }
}

fn snapshot(rows: &[&str], cols: u16) -> TerminalSnapshot {
    TerminalSnapshot {
        rows: rows
            .iter()
            .map(|text| TerminalRow {
                spans: vec![span(text)],
            })
            .collect(),
        num_rows: u16::try_from(rows.len()).unwrap_or(0),
        num_cols: cols,
        cursor_row: 0,
        cursor_col: 0,
        cursor_visible: false,
        title: String::new(),
        scrollback_offset: 0,
        scrollback_len: 0,
        input_modes: crate::mouse::TerminalInputModes::default(),
        is_alive: true,
        revision: 1,
    }
}

#[test]
fn selected_text_handles_single_and_multi_line_ranges() {
    let snap = snapshot(&["hello world", "second line", "third"], 20);
    let single =
        TerminalSelectionRange::new(TerminalCellPos::new(0, 0), TerminalCellPos::new(0, 4));
    assert_eq!(snap.selected_text(single), "hello");

    let multi = TerminalSelectionRange::new(TerminalCellPos::new(0, 6), TerminalCellPos::new(1, 5));
    assert_eq!(snap.selected_text(multi), "world\nsecond");

    let empty = TerminalSelectionRange::new(TerminalCellPos::new(0, 2), TerminalCellPos::new(0, 2));
    assert_eq!(snap.selected_text(empty), "");
}

#[test]
fn selection_contains_and_columns_for_row_cover_normalized_range() {
    let range = TerminalSelectionRange::new(TerminalCellPos::new(1, 3), TerminalCellPos::new(0, 1));
    assert!(range.contains_cell(0, 1, 10));
    assert!(range.contains_cell(0, 9, 10));
    assert!(range.contains_cell(1, 0, 10));
    assert!(range.contains_cell(1, 3, 10));
    assert!(!range.contains_cell(0, 0, 10));
    assert!(!range.contains_cell(1, 4, 10));
    assert_eq!(range.columns_for_row(0, 10), Some((1, 9)));
    assert_eq!(range.columns_for_row(1, 10), Some((0, 3)));
    assert_eq!(range.columns_for_row(2, 10), None);
}

#[test]
fn has_output_is_false_for_an_empty_screen() {
    let mut snap = snapshot(&[], 20);
    snap.rows = vec![TerminalRow::default(); 3];
    assert!(!snap.has_output());
}

#[test]
fn has_output_ignores_whitespace_only_rows() {
    let snap = snapshot(&["", "   ", "\t  "], 20);
    assert!(!snap.has_output());
}

#[test]
fn has_output_sees_one_visible_character() {
    let snap = snapshot(&["", "   x", ""], 20);
    assert!(snap.has_output());
}

#[test]
fn has_output_counts_content_only_in_scrollback() {
    let mut snap = snapshot(&["", ""], 20);
    snap.scrollback_len = 1;
    assert!(snap.has_output());
}
