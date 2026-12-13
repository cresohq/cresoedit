//! Scroll and hit-test arithmetic of the custom editor grid: rows have a fixed height and
//! columns a width in monospace characters, so pixels map to cells without a layout pass.

use creso_extensions::editors::{Cell, Column};

/// Height of one row in pixels.
pub(super) const ROW_HEIGHT: f32 = 20.0;
/// Font size of the grid in pixels.
pub(super) const FONT_SIZE: f32 = 13.0;
/// Space left of the first column.
pub(super) const PADDING_X: f32 = 12.0;
/// Width of the scrollbar track at the right edge.
pub(super) const SCROLLBAR_WIDTH: f32 = 10.0;
/// Smallest scrollbar thumb.
const MIN_THUMB: f32 = 24.0;

/// Whether two measured viewports (x, y, width, height) are the same up to rounding.
pub(super) fn same_viewport(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01)
}

/// Whole rows that fit in `height` (at least one).
pub(super) fn visible_rows(height: f32) -> u64 {
    if !height.is_finite() || height <= ROW_HEIGHT {
        return 1;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite, positive, and far below u64::MAX; a partly visible row does not count"
    )]
    let rows = (height / ROW_HEIGHT).floor() as u64;
    rows.max(1)
}

/// The first row after scrolling by `delta` pixels (positive scrolls down). The part of the
/// delta smaller than a row stays in `remainder` for the next event.
pub(super) fn scrolled(top: u64, delta: f32, remainder: &mut f32, max_top: u64) -> u64 {
    if !delta.is_finite() {
        return top.min(max_top);
    }
    let total = *remainder + delta / ROW_HEIGHT;
    let whole = total.trunc();
    *remainder = total - whole;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "whole rows of one scroll event, far below u64::MAX"
    )]
    let rows = whole.abs() as u64;
    let next = if whole < 0.0 {
        top.saturating_sub(rows)
    } else {
        top.saturating_add(rows)
    };
    // Only a scroll that runs into an edge forgets the rest; small steps away from it add up.
    if (whole < 0.0 && rows > top) || (whole > 0.0 && next >= max_top) {
        *remainder = 0.0;
    }
    next.min(max_top)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a pixel position needs no precision"
)]
const fn as_f32(value: u64) -> f32 {
    value as f32
}

/// Top and height of the scrollbar thumb in a track of `track` pixels, or `None` when every
/// row fits.
pub(super) fn thumb(top: u64, total: u64, visible: u64, track: f32) -> Option<(f32, f32)> {
    if total <= visible || track <= 0.0 {
        return None;
    }
    let height = (track * as_f32(visible) / as_f32(total)).clamp(MIN_THUMB.min(track), track);
    let max_top = total - visible;
    let position = (track - height) * as_f32(top.min(max_top)) / as_f32(max_top);
    Some((position, height))
}

/// The first row for a scrollbar drag at `y` pixels in a track of `track` pixels.
pub(super) fn top_for_track(y: f32, track: f32, total: u64, visible: u64) -> u64 {
    let max_top = total.saturating_sub(visible);
    if track <= 0.0 || !y.is_finite() {
        return 0;
    }
    let target = ((y / track).clamp(0.0, 1.0) * as_f32(max_top)).round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=max_top"
    )]
    let row = target.max(0.0) as u64;
    row.min(max_top)
}

/// Width of a column including its gap, in characters.
fn span(column: &Column) -> f32 {
    f32::from(column.width) + f32::from(column.gap)
}

/// Keep the row header fixed and shift by whole columns, so the first cell remains
/// readable and hit testing can use the same slice as the renderer.
pub(super) fn column_window(
    columns: &[Column],
    first: usize,
    cursor: usize,
    width: f32,
    header: u16,
    char_width: f32,
) -> std::ops::Range<usize> {
    let available = (width - PADDING_X - SCROLLBAR_WIDTH) / char_width
        - f32::from(header)
        - f32::from(u8::from(header != 0));
    let cursor = cursor.min(columns.len().saturating_sub(1));
    let mut start = first.min(cursor);
    let mut used = columns.get(cursor).map_or(0.0, |col| f32::from(col.width));
    for (index, col) in columns.iter().enumerate().take(cursor).rev() {
        used += span(col);
        if used > available {
            start = start.max(index + 1);
            break;
        }
    }
    let mut remaining = available;
    let mut end = start;
    for col in columns.iter().skip(start) {
        remaining -= span(col);
        end += 1;
        if remaining <= 0.0 {
            break;
        }
    }
    start..end
}

pub(super) fn clamp_selection(
    selection: &mut creso_extensions::editors::Selection,
    rows: u64,
    columns: usize,
) {
    let clamp = |cell: &mut Cell| {
        cell.row = cell.row.min(rows.saturating_sub(1));
        cell.column = cell
            .column
            .min(u16::try_from(columns.saturating_sub(1)).unwrap_or(u16::MAX));
    };
    clamp(&mut selection.cursor);
    if let Some(anchor) = &mut selection.anchor {
        clamp(anchor);
    }
}

/// The cell under the point `(x, y)` relative to the grid's top-left corner (below the
/// header row). `None` left of the first column, on the row header, or below the last row.
pub(super) fn cell_at(
    x: f32,
    y: f32,
    char_width: f32,
    header_width: u16,
    columns: &[Column],
    top: u64,
    rows: u64,
) -> Option<Cell> {
    if !x.is_finite() || !y.is_finite() || y < 0.0 || char_width <= 0.0 {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite and non-negative"
    )]
    let row = top.saturating_add((y / ROW_HEIGHT).floor() as u64);
    if row >= rows {
        return None;
    }
    let mut left = f32::from(header_width).mul_add(char_width, PADDING_X);
    if header_width > 0 {
        left += char_width;
    }
    if x < left {
        return None;
    }
    let mut last = 0;
    for (index, column) in columns.iter().enumerate() {
        let index = u16::try_from(index).ok()?;
        last = index;
        let right = span(column).mul_add(char_width, left);
        if x < right {
            return Some(Cell { row, column: index });
        }
        left = right;
    }
    // Right of the last column: the last cell of the row.
    (!columns.is_empty()).then_some(Cell { row, column: last })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(width: u16, gap: u8) -> Column {
        Column {
            title: String::new(),
            width,
            align: creso_extensions::editors::Align::Start,
            gap,
        }
    }

    #[test]
    fn scrolling_keeps_partial_rows_for_the_next_event() {
        let mut remainder = 0.0;
        assert_eq!(scrolled(5, ROW_HEIGHT * 2.5, &mut remainder, 100), 7);
        assert_eq!(scrolled(7, ROW_HEIGHT * 0.5, &mut remainder, 100), 8);
        assert_eq!(scrolled(8, -ROW_HEIGHT * 20.0, &mut remainder, 100), 0);
        assert_eq!(scrolled(90, ROW_HEIGHT * 50.0, &mut remainder, 100), 100);
        assert_eq!(scrolled(3, f32::NAN, &mut remainder, 2), 2);
    }

    #[test]
    fn small_trackpad_steps_leave_both_edges() {
        let mut remainder = 0.0;
        assert_eq!(scrolled(0, ROW_HEIGHT * 0.6, &mut remainder, 100), 0);
        assert_eq!(scrolled(0, ROW_HEIGHT * 0.6, &mut remainder, 100), 1);
        let mut remainder = 0.0;
        assert_eq!(scrolled(100, -ROW_HEIGHT * 0.6, &mut remainder, 100), 100);
        assert_eq!(scrolled(100, -ROW_HEIGHT * 0.6, &mut remainder, 100), 99);
    }

    #[test]
    fn the_thumb_and_track_agree() {
        assert_eq!(thumb(0, 10, 10, 200.0), None);
        let Some((top, height)) = thumb(0, 100, 10, 200.0) else {
            unreachable!("100 rows do not fit in 10");
        };
        assert!(top.abs() < 0.01 && (height - 24.0).abs() < 0.01);
        assert_eq!(top_for_track(200.0, 200.0, 100, 10), 90);
        assert_eq!(top_for_track(0.0, 200.0, 100, 10), 0);
        assert_eq!(top_for_track(100.0, 200.0, 100, 10), 45);
        assert_eq!(visible_rows(ROW_HEIGHT * 3.5), 3);
        assert_eq!(visible_rows(f32::NAN), 1);
    }

    #[test]
    fn wide_grid_tracks_cursor_and_shrinking_selection() {
        let columns = [column(4, 1), column(3, 1), column(2, 1), column(5, 0)];
        let visible = |first, cursor| column_window(&columns, first, cursor, 112.0, 2, 10.0);
        assert_eq!(visible(0, 0), 0..2);
        assert_eq!(visible(0, 2), 1..3);
        assert_eq!(visible(1, 3), 3..4);
        assert_eq!(visible(3, 0), 0..2);
        let mut selection = creso_extensions::editors::Selection {
            cursor: Cell { row: 4, column: 3 },
            anchor: Some(Cell { row: 2, column: 1 }),
        };
        clamp_selection(&mut selection, 2, 1);
        assert_eq!(selection.cursor, Cell { row: 1, column: 0 });
        assert_eq!(selection.anchor, Some(selection.cursor));
    }

    #[test]
    fn points_map_to_cells() {
        let columns = [column(4, 1), column(2, 0)];
        // 12 px padding, 2-char header + 1 spacer at 10 px per char: grid starts at 42 px.
        let cell = |x, y| cell_at(x, y, 10.0, 2, &columns, 10, 100);
        assert_eq!(cell(30.0, 5.0), None);
        assert_eq!(cell(42.0, 5.0), Some(Cell { row: 10, column: 0 }));
        assert_eq!(cell(91.0, 25.0), Some(Cell { row: 11, column: 0 }));
        assert_eq!(cell(92.0, 25.0), Some(Cell { row: 11, column: 1 }));
        assert_eq!(cell(500.0, 0.0), Some(Cell { row: 10, column: 1 }));
        assert_eq!(cell(50.0, ROW_HEIGHT * 95.0), None);
    }
}
