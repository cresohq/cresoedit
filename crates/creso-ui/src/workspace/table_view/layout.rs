//! Pixel arithmetic of the grid: fixed row heights and per-column widths, so scrolling and
//! hit testing need no layout pass. Everything here is free of GPUI.

use std::ops::Range;

use creso_core::Rope;
use creso_core::table::Table;

/// Height of one data row.
pub(super) const ROW_HEIGHT: f32 = 24.0;
/// Height of the column header row.
pub(super) const HEADER_HEIGHT: f32 = 26.0;
/// Font size of the cells.
pub(super) const FONT_SIZE: f32 = 13.0;
/// Space left and right of a cell's text.
pub(super) const CELL_PADDING: f32 = 8.0;
const MIN_COLUMN: f32 = 56.0;
const MAX_COLUMN: f32 = 360.0;
/// Characters a column is sized for at most.
pub(super) const MAX_SIZED_CHARS: usize = 48;
/// How many characters a cell shows before it is cut with `…`.
const MAX_SHOWN_CHARS: usize = 200;
/// Rows read to size the columns.
const SIZED_ROWS: usize = 200;

/// Left edges of the columns (and the right edge of the last one).
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Columns {
    edges: Vec<f32>,
}

impl Columns {
    /// Columns sized for `chars` characters each (plus padding) at `char_width`.
    pub(super) fn sized(chars: &[usize], char_width: f32) -> Self {
        let mut edges = Vec::with_capacity(chars.len() + 1);
        let mut x = 0.0;
        edges.push(x);
        for &count in chars {
            x += column_width(count, char_width);
            edges.push(x);
        }
        Self { edges }
    }

    pub(super) const fn count(&self) -> usize {
        self.edges.len().saturating_sub(1)
    }

    pub(super) fn total_width(&self) -> f32 {
        self.edges.last().copied().unwrap_or(0.0)
    }

    /// Left edge of `column`.
    pub(super) fn x(&self, column: usize) -> f32 {
        self.edges
            .get(column)
            .copied()
            .unwrap_or_else(|| self.total_width())
    }

    pub(super) fn width(&self, column: usize) -> f32 {
        match (self.edges.get(column), self.edges.get(column + 1)) {
            (Some(left), Some(right)) => right - left,
            _ => 0.0,
        }
    }

    /// The column under `x` (content coordinates), if any.
    pub(super) fn at(&self, x: f32) -> Option<usize> {
        if x < 0.0 || x >= self.total_width() {
            return None;
        }
        Some(
            self.edges
                .partition_point(|&edge| edge <= x)
                .saturating_sub(1),
        )
    }

    /// The columns that overlap `scroll_x..scroll_x + width`.
    pub(super) fn visible(&self, scroll_x: f32, width: f32) -> Range<usize> {
        let count = self.count();
        let first = self
            .edges
            .partition_point(|&edge| edge <= scroll_x)
            .saturating_sub(1)
            .min(count);
        let end = self
            .edges
            .partition_point(|&edge| edge < scroll_x + width)
            .min(count);
        first..end.max(first)
    }

    /// The horizontal scroll that shows all of `column` (or its start when it is wider than
    /// the view), changing `scroll_x` as little as possible.
    pub(super) fn reveal(&self, scroll_x: f32, column: usize, width: f32) -> f32 {
        let left = self.x(column);
        let right = left + self.width(column);
        if left < scroll_x || right - left > width {
            left
        } else if right > scroll_x + width {
            right - width
        } else {
            scroll_x
        }
    }
}

/// Width of a column sized for `chars` characters.
pub(super) fn column_width(chars: usize, char_width: f32) -> f32 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "at most MAX_SIZED_CHARS characters"
    )]
    let text = chars.min(MAX_SIZED_CHARS) as f32 * char_width;
    (text + CELL_PADDING + CELL_PADDING).clamp(MIN_COLUMN, MAX_COLUMN)
}

/// Width of the row number gutter for `rows` rows.
pub(super) fn gutter_width(rows: usize, char_width: f32) -> f32 {
    let digits = rows.max(1).ilog10() + 1;
    #[expect(clippy::cast_precision_loss, reason = "at most 20 digits")]
    let text = digits.max(2) as f32 * char_width;
    text + CELL_PADDING + CELL_PADDING
}

/// Whole rows that fit below the header in `height` (at least one).
pub(super) fn visible_rows(height: f32) -> usize {
    let body = height - HEADER_HEIGHT;
    if !body.is_finite() || body <= ROW_HEIGHT {
        return 1;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite, positive, and far below usize::MAX"
    )]
    let rows = (body / ROW_HEIGHT).floor() as usize;
    rows.max(1)
}

/// The first row on screen after scrolling `top` by `delta` pixels (positive: down).
/// `remainder` keeps the part of a row that did not add up to a whole one yet.
pub(super) fn scrolled(top: usize, delta: f32, remainder: &mut f32, max_top: usize) -> usize {
    let total = *remainder + delta;
    let rows = (total / ROW_HEIGHT).trunc();
    *remainder = rows.mul_add(-ROW_HEIGHT, total);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a scroll moves far fewer than isize::MAX rows"
    )]
    let rows = rows as isize;
    let next = top.saturating_add_signed(rows).min(max_top);
    if next == 0 || next == max_top {
        *remainder = 0.0;
    }
    next
}

/// The first row on screen after moving the view as little as possible to show `row`.
pub(super) const fn reveal_row(top: usize, visible: usize, row: usize) -> usize {
    if row < top {
        row
    } else if row >= top + visible {
        row + 1 - visible
    } else {
        top
    }
}

/// What a click on the grid hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hit {
    Corner,
    Column(usize),
    Row(usize),
    Cell((usize, usize)),
}

/// The part of the grid under (`x`, `y`), measured from its top left corner: the corner,
/// a column header, a row number, or a cell (clamped to the `rows` shown rows).
pub(super) fn hit_test(
    (x, y): (f32, f32),
    columns: &Columns,
    gutter: f32,
    scroll_x: f32,
    top: usize,
    rows: usize,
) -> Hit {
    let column = columns
        .at(x - gutter + scroll_x)
        .unwrap_or_else(|| columns.count().saturating_sub(1));
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to the screen"
    )]
    let row = top + ((y - HEADER_HEIGHT).max(0.0) / ROW_HEIGHT) as usize;
    let row = row.min(rows.saturating_sub(1));
    match (x < gutter, y < HEADER_HEIGHT) {
        (true, true) => Hit::Corner,
        (false, true) => Hit::Column(column),
        (true, false) => Hit::Row(row),
        (false, false) => Hit::Cell((row, column)),
    }
}

/// Top and height of the vertical scrollbar thumb when `total` rows do not all fit: `visible`
/// of them show from row `top` in a grid `height` tall.
pub(super) fn vertical_thumb(
    total: usize,
    visible: usize,
    top: usize,
    height: f32,
) -> Option<(f32, f32)> {
    if total <= visible {
        return None;
    }
    let track = height - HEADER_HEIGHT;
    #[expect(clippy::cast_precision_loss, reason = "a ratio for drawing")]
    let (share, start) = (visible as f32 / total as f32, top as f32 / total as f32);
    let thumb = (track * share).max(24.0);
    Some((
        HEADER_HEIGHT + start * (track - thumb).max(0.0) / (1.0 - share).max(0.01),
        thumb,
    ))
}

/// Spreadsheet-style name of column `index`: A … Z, AA, AB, ….
pub(super) fn column_name(index: usize) -> String {
    let mut name = Vec::new();
    let mut rest = index + 1;
    while rest > 0 {
        let digit = (rest - 1) % 26;
        name.push(b'A' + u8::try_from(digit).unwrap_or(0));
        rest = (rest - 1) / 26;
    }
    name.reverse();
    String::from_utf8(name).unwrap_or_default()
}

/// A value as one line for its cell: line breaks become `⏎`, tabs a space, and long text is
/// cut with `…`.
pub(super) fn cell_text(value: &str) -> String {
    let mut text = String::with_capacity(value.len().min(MAX_SHOWN_CHARS * 4));
    let mut chars = value.chars().peekable();
    let mut shown = 0;
    while let Some(ch) = chars.next() {
        if shown == MAX_SHOWN_CHARS {
            text.push('…');
            break;
        }
        match ch {
            '\r' if chars.peek() == Some(&'\n') => continue,
            '\n' | '\r' => text.push('⏎'),
            '\t' => text.push(' '),
            ch if ch.is_control() => text.push('·'),
            ch => text.push(ch),
        }
        shown += 1;
    }
    text
}

/// Characters each column is sized for, from the first rows (the header included).
pub(super) fn sample_widths(table: &Table, rope: &Rope) -> Vec<usize> {
    let mut widths = vec![0; table.column_count()];
    for (row, record) in table.records().iter().enumerate().take(SIZED_ROWS) {
        for (column, width) in widths.iter_mut().enumerate().take(record.cells().len()) {
            let chars = cell_text(&table.value(rope, row, column)).chars().count();
            *width = (*width).max(chars.min(MAX_SIZED_CHARS));
        }
    }
    widths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_find_their_edges_and_visible_range() {
        let columns = Columns::sized(&[1, 20, 100], 10.0);
        assert_eq!(columns.count(), 3);
        assert!((columns.width(0) - MIN_COLUMN).abs() < f32::EPSILON);
        assert!((columns.width(1) - 216.0).abs() < f32::EPSILON);
        assert!((columns.width(2) - MAX_COLUMN).abs() < f32::EPSILON);
        assert_eq!(columns.at(0.0), Some(0));
        assert_eq!(columns.at(60.0), Some(1));
        assert_eq!(columns.at(10_000.0), None);
        assert_eq!(columns.visible(0.0, 100.0), 0..2);
        assert_eq!(columns.visible(300.0, 10.0), 2..3);
        assert_eq!(Columns::default().visible(0.0, 100.0), 0..0);
    }

    #[test]
    fn revealing_a_column_scrolls_as_little_as_possible() {
        let columns = Columns::sized(&[20, 20, 20], 10.0);
        assert!((columns.reveal(0.0, 0, 300.0)).abs() < f32::EPSILON);
        assert!((columns.reveal(0.0, 2, 300.0) - 348.0).abs() < f32::EPSILON);
        assert!((columns.reveal(400.0, 0, 300.0)).abs() < f32::EPSILON);
    }

    #[test]
    fn rows_scroll_by_whole_rows_and_keep_the_rest() {
        let mut remainder = 0.0;
        assert_eq!(scrolled(0, 30.0, &mut remainder, 100), 1);
        assert!((remainder - 6.0).abs() < 0.001);
        assert_eq!(scrolled(1, 18.0, &mut remainder, 100), 2);
        assert_eq!(scrolled(2, -1000.0, &mut remainder, 100), 0);
        assert!(remainder.abs() < f32::EPSILON);
        assert_eq!(scrolled(0, 1e6, &mut remainder, 100), 100);
        assert_eq!(reveal_row(10, 5, 3), 3);
        assert_eq!(reveal_row(10, 5, 16), 12);
        assert_eq!(reveal_row(10, 5, 12), 10);
        assert_eq!(visible_rows(ROW_HEIGHT.mul_add(10.5, HEADER_HEIGHT)), 10);
        assert_eq!(visible_rows(0.0), 1);
    }

    #[test]
    fn hit_tests_and_sizes_the_scrollbar() {
        let columns = Columns::sized(&[20, 20], 10.0);
        let at = |x, y| hit_test((x, y), &columns, 40.0, 0.0, 10, 100);
        assert_eq!(at(10.0, 10.0), Hit::Corner);
        assert_eq!(at(50.0, 10.0), Hit::Column(0));
        assert_eq!(at(10.0, HEADER_HEIGHT + 1.0), Hit::Row(10));
        assert_eq!(
            at(300.0, ROW_HEIGHT.mul_add(2.5, HEADER_HEIGHT)),
            Hit::Cell((12, 1))
        );
        assert_eq!(at(50.0, 1e6), Hit::Cell((99, 0)));
        assert_eq!(vertical_thumb(10, 20, 0, 500.0), None);
        let (top, height) = vertical_thumb(100, 10, 0, 500.0).unwrap_or_default();
        assert!((top - HEADER_HEIGHT).abs() < 0.01 && height >= 24.0);
    }

    #[test]
    fn names_columns_like_a_spreadsheet() {
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(27), "AB");
        assert_eq!(column_name(701), "ZZ");
        assert_eq!(column_name(702), "AAA");
    }

    #[test]
    fn cell_text_is_one_short_line() {
        assert_eq!(cell_text("two\nlines\r\nend"), "two⏎lines⏎end");
        assert_eq!(cell_text("a\tb"), "a b");
        let long = "x".repeat(500);
        assert_eq!(cell_text(&long).chars().count(), MAX_SHOWN_CHARS + 1);
        assert!(gutter_width(5, 10.0) < gutter_width(100_000, 10.0));
    }

    #[test]
    fn columns_are_sized_from_the_first_rows() {
        let rope = Rope::from_str("id,name\n1,\"a long name\"\n2\n");
        let table = Table::parse(&rope, creso_core::table::Delimiter::Comma);
        let widths = table.map_or_else(|_| Vec::new(), |table| sample_widths(&table, &rope));
        assert_eq!(widths, [2, 11]);
    }
}
