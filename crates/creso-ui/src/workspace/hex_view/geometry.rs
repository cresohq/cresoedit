//! Scroll and hit-test arithmetic of the hex rows: everything is a whole row of fixed height
//! and a monospace column, so no layout is needed to map pixels to bytes.

use creso_core::hex::{BYTES_PER_ROW, HexPane, RowLayout, row_count};

/// Height of one row in pixels.
pub(super) const ROW_HEIGHT: f32 = 20.0;
/// Font size of the rows in pixels.
pub(super) const FONT_SIZE: f32 = 13.0;
/// Space left of the offset column.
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
    // Truncation is intended: a partly visible row does not count.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite, positive, and far below u64::MAX"
    )]
    let rows = (height / ROW_HEIGHT).floor() as u64;
    rows.max(1)
}

/// The largest first row for a buffer of `len` bytes with `visible` rows on screen.
pub(super) const fn max_top_row(len: u64, visible: u64) -> u64 {
    row_count(len).saturating_sub(visible)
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
    if next >= max_top || next == 0 {
        *remainder = 0.0;
    }
    next.min(max_top)
}

/// The first row that keeps `row` on screen, moving as little as possible.
pub(super) const fn revealed(top: u64, row: u64, visible: u64) -> u64 {
    if row < top {
        row
    } else if row >= top + visible {
        row + 1 - visible
    } else {
        top
    }
}

/// Top and height of the scrollbar thumb in a track of `track` pixels, or `None` when
/// everything fits.
pub(super) fn thumb(top: u64, len: u64, visible: u64, track: f32) -> Option<(f32, f32)> {
    let total = row_count(len);
    if total <= visible || track <= 0.0 {
        return None;
    }
    let fraction = |value: u64| -> f32 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a pixel position needs no precision"
        )]
        let ratio = value as f32 / total as f32;
        ratio
    };
    let height = (fraction(visible) * track).clamp(MIN_THUMB.min(track), track);
    let max_top = max_top_row(len, visible).max(1);
    #[expect(
        clippy::cast_precision_loss,
        reason = "a pixel position needs no precision"
    )]
    let progress = top.min(max_top) as f32 / max_top as f32;
    Some((progress * (track - height), height))
}

/// The first row for a click or drag at `y` pixels down a track of `track` pixels.
pub(super) fn top_for_track(y: f32, track: f32, len: u64, visible: u64) -> u64 {
    let max_top = max_top_row(len, visible);
    if track <= 0.0 || !y.is_finite() {
        return 0;
    }
    let progress = (y / track).clamp(0.0, 1.0);
    #[expect(
        clippy::cast_precision_loss,
        reason = "a scroll position needs no precision"
    )]
    let target = (progress * max_top as f32).round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "between zero and max_top"
    )]
    let row = target as u64;
    row.min(max_top)
}

/// The byte under a point `(x, y)` relative to the rows' top-left corner: its offset (at most
/// `len`, the append position), pane, and whether it is on the second hex digit.
pub(super) fn byte_at(x: f32, y: f32, char_width: f32, top: u64, len: u64) -> (u64, HexPane, bool) {
    let layout = RowLayout::for_len(len);
    let column = if char_width > 0.0 && x > PADDING_X {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a positive column on screen"
        )]
        let column = ((x - PADDING_X) / char_width).floor() as usize;
        column
    } else {
        0
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a visible row index"
    )]
    let row_on_screen = (y.max(0.0) / ROW_HEIGHT).floor() as u64;
    let (pane, index, low) = layout.hit(column);
    let offset = (top + row_on_screen)
        .saturating_mul(BYTES_PER_ROW)
        .saturating_add(index as u64);
    if offset >= len {
        return (len, pane, false);
    }
    (offset, pane, low)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_fit_and_scroll_by_whole_rows() {
        assert_eq!(visible_rows(0.0), 1);
        assert_eq!(visible_rows(ROW_HEIGHT * 10.5), 10);
        assert_eq!(max_top_row(16 * 100, 10), 91);
        assert_eq!(max_top_row(10, 10), 0);
        let mut remainder = 0.0;
        assert_eq!(scrolled(5, ROW_HEIGHT * 2.5, &mut remainder, 100), 7);
        assert!((remainder - 0.5).abs() < 1e-4);
        assert_eq!(scrolled(7, ROW_HEIGHT * 0.5, &mut remainder, 100), 8);
        assert_eq!(scrolled(8, -ROW_HEIGHT * 20.0, &mut remainder, 100), 0);
        assert_eq!(scrolled(90, ROW_HEIGHT * 50.0, &mut remainder, 100), 100);
        assert_eq!(scrolled(3, f32::NAN, &mut remainder, 2), 2);
    }

    #[test]
    fn revealing_moves_as_little_as_possible() {
        assert_eq!(revealed(10, 12, 5), 10);
        assert_eq!(revealed(10, 4, 5), 4);
        assert_eq!(revealed(10, 20, 5), 16);
    }

    #[test]
    fn the_thumb_follows_the_scroll_position() {
        assert_eq!(thumb(0, 100, 10, 200.0), None);
        let len = 16 * 1000;
        let (top, height) = thumb(0, len, 100, 500.0).unwrap_or_default();
        assert!(top.abs() < 1e-3 && (height - 50.0).abs() < 1.0);
        let (top, height) = thumb(max_top_row(len, 100), len, 100, 500.0).unwrap_or_default();
        assert!((top + height - 500.0).abs() < 1e-3);
        // Huge files keep a usable thumb.
        let (_, height) = thumb(0, u64::MAX / 2, 40, 500.0).unwrap_or_default();
        assert!((height - MIN_THUMB).abs() < 1e-3);
        assert_eq!(top_for_track(0.0, 500.0, len, 100), 0);
        assert_eq!(top_for_track(500.0, 500.0, len, 100), max_top_row(len, 100));
        assert_eq!(top_for_track(250.0, 500.0, len, 100), 451);
    }

    #[test]
    fn points_map_to_bytes_and_stop_at_the_append_position() {
        let char_width = 8.0;
        let layout = RowLayout::for_len(100);
        let x_of = |col: usize| {
            #[expect(clippy::cast_precision_loss, reason = "test columns are small")]
            let x = (col as f32).mul_add(char_width, PADDING_X + 1.0);
            x
        };
        let y_row = |row: f32| row.mul_add(ROW_HEIGHT, 2.0);
        assert_eq!(
            byte_at(x_of(layout.hex_col(3)), y_row(1.0), 8.0, 0, 100),
            (19, HexPane::Hex, false)
        );
        assert_eq!(
            byte_at(x_of(layout.hex_col(3) + 1), y_row(0.0), 8.0, 2, 100),
            (35, HexPane::Hex, true)
        );
        assert_eq!(
            byte_at(x_of(layout.text_col(15)), y_row(0.0), 8.0, 0, 100),
            (15, HexPane::Text, false)
        );
        assert_eq!(
            byte_at(x_of(layout.hex_col(9)), y_row(6.0), 8.0, 0, 100),
            (100, HexPane::Hex, false)
        );
        assert_eq!(byte_at(0.0, 0.0, 8.0, 0, 0), (0, HexPane::Hex, false));
    }
}
