use proptest::prelude::*;

use super::{CellLayout, RowCell};

/// Row text and layout for `cells`, given as `(text, width)` from left to right.
fn row(cells: &[(&str, usize)]) -> (String, CellLayout) {
    let mut text = String::new();
    let mut layout = CellLayout::default();
    let mut chars = 0;
    for (piece, width) in cells {
        let count = piece.chars().count();
        layout.push_cell(chars, count, *width);
        text.push_str(piece);
        chars += count;
    }
    (text, layout)
}

#[test]
fn plain_rows_map_chars_to_columns_one_to_one() {
    let (text, layout) = row(&[("a", 1), ("b", 1), (" ", 1)]);
    assert!(layout.is_plain());
    assert_eq!(layout.cell_of_char(2), (2, 1));
    assert_eq!(layout.cell_of_char(10), (10, 1));
    let cols: Vec<usize> = layout.cells(&text, 0).map(|cell| cell.col).collect();
    assert_eq!(cols, [0, 1, 2]);
}

#[test]
fn wide_glyphs_take_two_columns() {
    // `日本語 abc` as the emulator lays it out.
    let (text, layout) = row(&[
        ("日", 2),
        ("本", 2),
        ("語", 2),
        (" ", 1),
        ("a", 1),
        ("b", 1),
        ("c", 1),
    ]);
    assert!(!layout.is_plain());
    assert_eq!(layout.cell_of_char(1), (2, 2));
    assert_eq!(layout.cell_of_char(3), (6, 1));
    assert_eq!(layout.cell_of_char(6), (9, 1));
    assert_eq!(layout.cell_of_char(7), (10, 1));
    assert_eq!(layout.columns_of_chars(0, 1), (0, 3));
    let cells: Vec<RowCell<'_>> = layout.cells(&text, 0).collect();
    assert_eq!(
        cells.get(2).map(|cell| (cell.text, cell.col)),
        Some(("語", 4))
    );
    assert_eq!(
        cells.get(4).map(|cell| (cell.text, cell.col)),
        Some(("a", 7))
    );
    // A later span starts at char 4 (`abc`).
    let tail: Vec<usize> = layout.cells("abc", 4).map(|cell| cell.col).collect();
    assert_eq!(tail, [7, 8, 9]);
}

#[test]
fn combining_marks_stay_in_one_cell() {
    let (text, layout) = row(&[("e\u{301}", 1), ("x", 1), ("👍\u{fe0f}", 2), ("y", 1)]);
    assert_eq!(layout.cell_of_char(0), (0, 1));
    assert_eq!(layout.cell_of_char(1), (0, 1));
    assert_eq!(layout.cell_of_char(2), (1, 1));
    assert_eq!(layout.cell_of_char(4), (2, 2));
    assert_eq!(layout.cell_of_char(5), (4, 1));
    let cells: Vec<(&str, usize, usize)> = layout
        .cells(&text, 0)
        .map(|cell| (cell.text, cell.col, cell.width))
        .collect();
    assert_eq!(
        cells,
        [
            ("e\u{301}", 0, 1),
            ("x", 1, 1),
            ("👍\u{fe0f}", 2, 2),
            ("y", 4, 1)
        ]
    );
}

fn glyph() -> impl Strategy<Value = (&'static str, usize)> {
    prop_oneof![
        Just(("a", 1)),
        Just((" ", 1)),
        Just(("é", 1)),
        Just(("e\u{301}", 1)),
        Just(("日", 2)),
        Just(("👍\u{fe0f}", 2)),
    ]
}

proptest! {
    #[test]
    fn cells_cover_the_row_without_gaps(glyphs in prop::collection::vec(glyph(), 0..24)) {
        let (text, layout) = row(&glyphs);
        let cells: Vec<RowCell<'_>> = layout.cells(&text, 0).collect();
        prop_assert_eq!(cells.len(), glyphs.len());
        let mut col = 0;
        let mut first_char = 0;
        for (index, (cell, (piece, width))) in cells.iter().zip(&glyphs).enumerate() {
            prop_assert_eq!(cell.text, *piece);
            prop_assert_eq!((cell.col, cell.width), (col, *width));
            for offset in 0..piece.chars().count() {
                prop_assert_eq!(layout.cell_of_char(first_char + offset), (col, *width));
            }
            // Iterating from this cell yields the same cells as the whole row.
            let start_byte = text.len() - glyphs.iter().skip(index).map(|(p, _)| p.len()).sum::<usize>();
            let suffix: Vec<RowCell<'_>> = layout
                .cells(text.get(start_byte..).unwrap_or_default(), first_char)
                .collect();
            prop_assert_eq!(suffix.as_slice(), cells.get(index..).unwrap_or_default());
            col += width;
            first_char += piece.chars().count();
        }
    }
}
