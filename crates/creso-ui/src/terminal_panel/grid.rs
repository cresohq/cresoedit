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

/// Fallback monospace advance when the live font has not been measured yet.
const HEURISTIC_CHAR_W_RATIO: f32 = 0.62;

/// Must match `BASE_REM_SIZE_PX` in `workspace/config.rs` (rem size at 100% UI scale).
const BASE_REM_SIZE_PX: f32 = 16.0;

/// Resize seam height in absolute pixels (`view.rs` top handle `.h(px(6.0))`).
const PANEL_RESIZE_HANDLE_PX: f32 = 6.0;

/// Tab strip height in rems (`view.rs` header `.h(rems(1.9))`).
const PANEL_HEADER_REMS: f32 = 1.9;

/// Header bottom border in absolute pixels (`view.rs` `.border_b_1()`).
const PANEL_HEADER_BORDER_PX: f32 = 1.0;

/// Vertical padding around the VT grid in rems (`view.rs` `.py_1p5()` → 0.375rem × 2).
const PANEL_GRID_PADDING_Y_REMS: f32 = 0.75;

/// Sub-pixel slack so a packed row count is not clipped by layout rounding.
const GRID_HEIGHT_SLACK_PX: f32 = 1.0;

/// Vertical chrome above the interactive VT canvas for a given UI scale.
///
/// Kept in lockstep with [`crate::terminal_panel::view`] panel layout so PTY row
/// counts never exceed the painted canvas when the panel is dragged shorter.
#[must_use]
pub(super) fn terminal_panel_chrome_height(ui_scale: f32) -> f32 {
    let scale = if ui_scale.is_finite() && ui_scale > 0.0 {
        ui_scale
    } else {
        1.0
    };
    let rem = BASE_REM_SIZE_PX * scale;
    PANEL_GRID_PADDING_Y_REMS.mul_add(
        rem,
        PANEL_HEADER_REMS.mul_add(rem, PANEL_RESIZE_HANDLE_PX + PANEL_HEADER_BORDER_PX),
    )
}

/// Layout metrics used both for painting the terminal grid and for mouse hit-testing.
///
/// `char_w` must be the same value for PTY column sizing, cell painting, and pointer
/// hit-testing — otherwise selection highlights drift away from the cursor.
#[derive(Clone, Copy, Debug)]
pub(super) struct TerminalGridMetrics {
    pub(super) font_px: f32,
    pub(super) line_h: f32,
    pub(super) char_w: f32,
}

impl TerminalGridMetrics {
    pub(super) fn from_ui_scale(ui_scale: f32) -> Self {
        let font = (12.5 * ui_scale).max(9.0);
        let line = (font * 1.42).max(12.0);
        let char_w = (font * HEURISTIC_CHAR_W_RATIO).max(5.0);
        Self {
            font_px: font,
            line_h: line,
            char_w,
        }
    }

    /// Replaces the heuristic cell width with a measured monospace advance.
    ///
    /// Non-finite or non-positive values leave the metrics unchanged.
    #[must_use]
    pub(super) fn with_char_w(mut self, char_w: f32) -> Self {
        if char_w.is_finite() && char_w > 0.0 {
            self.char_w = char_w.max(1.0);
        }
        self
    }

    pub(super) fn grid_size(self, width: f32, height: f32) -> (u16, u16) {
        let cols = clamp_f32_to_u16(width / self.char_w, 20, 240);
        // Floor to whole rows that fit; never force a minimum that exceeds `height`
        // (that clipped the bottom line when the panel was dragged short).
        let usable_h = (height - GRID_HEIGHT_SLACK_PX).max(0.0);
        let rows = clamp_f32_to_u16(usable_h / self.line_h, 1, 80);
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
    use super::{
        TerminalGridMetrics, clamp_f32_to_scroll_lines, clamp_f32_to_u16,
        terminal_panel_chrome_height,
    };
    use creso_core::{MIN_TERMINAL_HEIGHT, MIN_UI_SCALE};
    use creso_terminal::TerminalCellPos;

    #[test]
    fn bounds_grid_dimensions_and_respects_interface_scale() {
        let metrics = TerminalGridMetrics::from_ui_scale(1.0);
        assert_eq!(metrics.grid_size(0.0, 0.0), (1, 20));
        // (400 - 1px slack) / 17.75 line_h → 22 rows.
        assert_eq!(metrics.grid_size(800.0, 400.0), (22, 103));
        assert_eq!(metrics.grid_size(10_000.0, 10_000.0), (80, 240));
        assert_eq!(
            TerminalGridMetrics::from_ui_scale(2.0).grid_size(800.0, 400.0),
            (11, 51)
        );
    }

    #[test]
    fn chrome_height_matches_panel_layout_constants() {
        // handle 6 + border 1 + header 30.4 + py 12 = 49.4 at 100% scale.
        assert!((terminal_panel_chrome_height(1.0) - 49.4).abs() < 1e-4);
        assert!((terminal_panel_chrome_height(2.0) - 91.8).abs() < 1e-4);
        assert!((terminal_panel_chrome_height(f32::NAN) - 49.4).abs() < 1e-4);
    }

    #[test]
    fn row_count_fits_inside_minimum_panel_canvas() {
        for scale in [MIN_UI_SCALE, 1.0, 1.5, 2.0] {
            let metrics = TerminalGridMetrics::from_ui_scale(scale);
            let panel_h = MIN_TERMINAL_HEIGHT * scale;
            let canvas_h = (panel_h - terminal_panel_chrome_height(scale)).max(0.0);
            let (rows, _) = metrics.grid_size(800.0, canvas_h);
            let painted = f32::from(rows) * metrics.line_h;
            assert!(
                painted <= canvas_h + 1e-3,
                "scale={scale}: {rows} rows need {painted}px but canvas is only {canvas_h}px"
            );
        }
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
    fn measured_char_width_drives_hit_testing_and_column_count() {
        // Wider cells than the 0.62 heuristic → fewer columns and earlier hit columns.
        let measured = TerminalGridMetrics::from_ui_scale(1.0).with_char_w(10.0);
        assert_eq!(measured.grid_size(800.0, 400.0), (22, 80));
        assert_eq!(
            measured.cell_at(20.0, 20.0, 4, 10),
            TerminalCellPos::new(1, 2)
        );
        assert_eq!(
            measured.cell_at(25.0, 0.0, 4, 10),
            TerminalCellPos::new(0, 2)
        );

        // Invalid measurements keep the heuristic width.
        let heuristic = TerminalGridMetrics::from_ui_scale(1.0);
        assert_eq!(heuristic.with_char_w(f32::NAN).char_w, heuristic.char_w);
        assert_eq!(heuristic.with_char_w(0.0).char_w, heuristic.char_w);
        assert_eq!(heuristic.with_char_w(-4.0).char_w, heuristic.char_w);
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
