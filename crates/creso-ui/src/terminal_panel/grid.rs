use creso_terminal::TerminalCellPos;
use num_traits::ToPrimitive as _;

/// Converts a bounded non-negative float into a `u16` within `[min, max]`.
fn clamp_f32_to_u16(value: f32, min: u16, max: u16) -> u16 {
    if !value.is_finite() {
        return min;
    }
    value
        .floor()
        .clamp(f32::from(min), f32::from(max))
        .to_u16()
        .unwrap_or(min)
}

/// Converts a bounded scroll delta float into an `isize` within `[-64, 64]`.
pub(super) fn clamp_f32_to_scroll_lines(value: f32) -> isize {
    if !value.is_finite() {
        return 0;
    }
    value.round().clamp(-64.0, 64.0).to_isize().unwrap_or(0)
}

/// Layout metrics used both for painting the terminal grid and for mouse hit-testing.
#[derive(Clone, Copy, Debug)]
pub(super) struct TerminalGridMetrics {
    pub(super) font_px: f32,
    pub(super) line_h: f32,
    char_w: f32,
}

impl TerminalGridMetrics {
    pub(super) fn from_ui_scale(ui_scale: f32) -> Self {
        let font = (12.5 * ui_scale).max(9.0);
        let line = (font * 1.42).max(12.0);
        let char_w = (font * 0.62).max(5.0);
        Self {
            font_px: font,
            line_h: line,
            char_w,
        }
    }

    pub(super) fn grid_size(self, width: f32, height: f32) -> (u16, u16) {
        let cols = clamp_f32_to_u16(width / self.char_w, 20, 240);
        // Keep one line of slack so the bottom row is not clipped by panel chrome /
        // padding / sub-pixel rounding when the canvas is packed with output.
        let usable_h = (height - self.line_h).max(0.0);
        let rows = clamp_f32_to_u16(usable_h / self.line_h, 4, 80);
        (rows, cols)
    }

    pub(super) fn cell_at(self, x: f32, y: f32, num_rows: u16, num_cols: u16) -> TerminalCellPos {
        let row_f = (y / self.line_h).floor();
        let col_f = (x / self.char_w).floor();
        let max_row = num_rows.saturating_sub(1);
        let max_col = num_cols.saturating_sub(1);
        TerminalCellPos::new(
            clamp_f32_to_u16(row_f, 0, max_row),
            clamp_f32_to_u16(col_f, 0, max_col),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{TerminalGridMetrics, clamp_f32_to_scroll_lines, clamp_f32_to_u16};
    use creso_terminal::TerminalCellPos;

    #[test]
    fn bounds_grid_dimensions_and_respects_interface_scale() {
        let metrics = TerminalGridMetrics::from_ui_scale(1.0);
        assert_eq!(metrics.grid_size(0.0, 0.0), (4, 20));
        // 400px height / 17.75 line_h, minus one reserved line → 21 rows.
        assert_eq!(metrics.grid_size(800.0, 400.0), (21, 103));
        assert_eq!(metrics.grid_size(10_000.0, 10_000.0), (80, 240));
        assert_eq!(
            TerminalGridMetrics::from_ui_scale(2.0).grid_size(800.0, 400.0),
            (10, 51)
        );
    }

    #[test]
    fn maps_pointer_to_a_cell_and_clamps_dragging_outside() {
        let metrics = TerminalGridMetrics::from_ui_scale(1.0);
        assert_eq!(
            metrics.cell_at(20.0, 20.0, 4, 10),
            TerminalCellPos::new(1, 2)
        );
        assert_eq!(
            metrics.cell_at(-30.0, 200.0, 4, 10),
            TerminalCellPos::new(3, 0)
        );
        assert_eq!(
            metrics.cell_at(300.0, 0.0, 4, 10),
            TerminalCellPos::new(0, 9)
        );
        assert_eq!(
            metrics.cell_at(20.0, 20.0, 0, 0),
            TerminalCellPos::new(0, 0)
        );
    }

    #[test]
    fn floors_grid_dimensions_and_uses_the_minimum_for_nonfinite_values() {
        assert_eq!(clamp_f32_to_u16(5.99, 4, 10), 5);
        assert_eq!(clamp_f32_to_u16(-1.0, 4, 10), 4);
        assert_eq!(clamp_f32_to_u16(f32::from(u16::MAX), 0, u16::MAX), u16::MAX);
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(clamp_f32_to_u16(value, 4, 10), 4);
            assert_eq!(clamp_f32_to_scroll_lines(value), 0);
        }
    }

    #[test]
    fn rounds_and_limits_scroll_distance() {
        assert_eq!(clamp_f32_to_scroll_lines(2.8), 3);
        assert_eq!(clamp_f32_to_scroll_lines(-2.5), -3);
        assert_eq!(clamp_f32_to_scroll_lines(-200.0), -64);
        assert_eq!(clamp_f32_to_scroll_lines(200.0), 64);
    }
}
