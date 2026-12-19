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

/// Pixel scroll distance that counts as one terminal line.
pub(super) const SCROLL_PIXELS_PER_LINE: f32 = 18.0;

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

/// Horizontal padding around the VT grid in rems (`view.rs` `.px_2p5()` → 0.625rem × 2).
const PANEL_GRID_PADDING_X_REMS: f32 = 1.25;

/// Dock resize seam width in absolute pixels (`render_dock_resizer` `.w(px(6.0))`).
const DOCK_RESIZER_PX: f32 = 6.0;

/// Sub-pixel slack so a packed row count is not clipped by layout rounding.
const GRID_HEIGHT_SLACK_PX: f32 = 1.0;

/// Sub-pixel slack so a packed column count is not clipped by layout rounding.
const GRID_WIDTH_SLACK_PX: f32 = 1.0;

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

/// Horizontal padding inside the terminal panel around the VT canvas.
#[must_use]
pub(super) fn terminal_panel_horizontal_padding(ui_scale: f32) -> f32 {
    let scale = if ui_scale.is_finite() && ui_scale > 0.0 {
        ui_scale
    } else {
        1.0
    };
    PANEL_GRID_PADDING_X_REMS * BASE_REM_SIZE_PX * scale
}

/// Estimates the painted VT canvas width from the workspace layout.
///
/// Subtracts visible sidebar / agent dock (plus their resize seams) and the
/// terminal panel's horizontal padding. When `painted_canvas_w` is available,
/// the result is clamped to that width so any unmodeled chrome still cannot
/// inflate the PTY column count past the visible area (which would clip lines
/// instead of wrapping them).
#[must_use]
pub(super) fn terminal_canvas_width(
    viewport_w: f32,
    ui_scale: f32,
    sidebar_visible: bool,
    sidebar_width: f32,
    agent_dock_visible: bool,
    agent_dock_width: f32,
    painted_canvas_w: Option<f32>,
) -> f32 {
    let scale = if ui_scale.is_finite() && ui_scale > 0.0 {
        ui_scale
    } else {
        1.0
    };
    let viewport = if viewport_w.is_finite() && viewport_w > 0.0 {
        viewport_w
    } else {
        0.0
    };

    let mut reserved = terminal_panel_horizontal_padding(scale);
    if sidebar_visible {
        let side_w = if sidebar_width.is_finite() && sidebar_width > 0.0 {
            sidebar_width * scale
        } else {
            0.0
        };
        reserved += side_w + DOCK_RESIZER_PX;
    }
    if agent_dock_visible {
        let dock_w = if agent_dock_width.is_finite() && agent_dock_width > 0.0 {
            agent_dock_width * scale
        } else {
            0.0
        };
        reserved += dock_w + DOCK_RESIZER_PX;
    }

    let mut avail = (viewport - reserved).max(0.0);
    if let Some(painted) = painted_canvas_w
        && painted.is_finite()
        && painted > 0.0
    {
        avail = avail.min(painted);
    }
    avail
}

/// Display scale assumed until a window reports its real one.
const DEFAULT_SCALE_FACTOR: f32 = 1.0;

/// Layout metrics used both for painting the terminal grid and for mouse hit-testing.
///
/// `char_w` must be the same value for PTY column sizing, cell painting, and pointer
/// hit-testing — otherwise selection highlights drift away from the cursor.
///
/// GPUI rounds every explicit width and height to whole device pixels before layout.
/// A row of one-cell elements `char_w` wide would therefore advance by the rounded
/// width per cell and drift away from the glyphs the font draws at `col * char_w`.
/// Cells are painted between [`Self::col_edge`]s instead, which are snapped to the
/// device-pixel grid once per edge, so the error never exceeds half a device pixel.
/// [`Self::cell_at`] hit-tests against the same edges.
#[derive(Clone, Copy, Debug)]
pub(super) struct TerminalGridMetrics {
    pub(super) font_px: f32,
    pub(super) line_h: f32,
    pub(super) char_w: f32,
    /// Device pixels per logical pixel of the window that paints the grid.
    pub(super) scale_factor: f32,
}

impl TerminalGridMetrics {
    pub(super) fn from_font(font_size: f32, ui_scale: f32) -> Self {
        let font = (font_size * ui_scale).max(9.0);
        let line = (font * 1.42).max(12.0);
        let char_w = (font * HEURISTIC_CHAR_W_RATIO).max(5.0);
        Self {
            font_px: font,
            line_h: line,
            char_w,
            scale_factor: DEFAULT_SCALE_FACTOR,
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

    /// Sets the window's device scale factor used to snap cell edges.
    ///
    /// Non-finite or non-positive values leave the metrics unchanged.
    #[must_use]
    pub(super) fn with_scale_factor(mut self, scale_factor: f32) -> Self {
        if scale_factor.is_finite() && scale_factor > 0.0 {
            self.scale_factor = scale_factor;
        }
        self
    }

    pub(super) fn grid_size(self, width: f32, height: f32) -> (u16, u16) {
        // Floor to whole cells that fit; never force a minimum that exceeds the
        // canvas (over-counted columns clip long lines instead of wrapping).
        let usable_w = (width - GRID_WIDTH_SLACK_PX).max(0.0);
        let cols = clamp_f32_to_u16(usable_w / self.char_w, 20, 240);
        let usable_h = (height - GRID_HEIGHT_SLACK_PX).max(0.0);
        let rows = clamp_f32_to_u16(usable_h / self.line_h, 1, 80);
        (rows, cols)
    }

    /// Left edge of column `col` from the canvas origin, on the device-pixel grid.
    pub(super) fn col_edge(self, col: u16) -> f32 {
        snap_to_device_pixels(f32::from(col) * self.char_w, self.scale_factor)
    }

    /// Top edge of row `row` from the canvas origin, on the device-pixel grid.
    pub(super) fn row_edge(self, row: u16) -> f32 {
        snap_to_device_pixels(f32::from(row) * self.line_h, self.scale_factor)
    }

    /// Painted width of `cols` cells starting at column `start`.
    ///
    /// A whole number of device pixels, so GPUI's layout rounding keeps it as is.
    pub(super) fn span_width(self, start: u16, cols: u16) -> f32 {
        self.col_edge(start.saturating_add(cols)) - self.col_edge(start)
    }

    /// Painted height of row `row`.
    pub(super) fn row_height(self, row: u16) -> f32 {
        self.row_edge(row.saturating_add(1)) - self.row_edge(row)
    }

    /// The cell under a point given relative to the canvas origin, clamped to the grid.
    pub(super) fn cell_at(self, x: f32, y: f32, num_rows: u16, num_cols: u16) -> TerminalCellPos {
        TerminalCellPos::new(
            snapped_index_at(y, self.line_h, num_rows, |row| self.row_edge(row)),
            snapped_index_at(x, self.char_w, num_cols, |col| self.col_edge(col)),
        )
    }
}

/// Rounds a logical length to whole device pixels like GPUI's layout does
/// (in device pixels, halves toward zero).
fn snap_to_device_pixels(logical: f32, scale_factor: f32) -> f32 {
    let device = logical * scale_factor;
    (device.abs() - 0.5).ceil().copysign(device) / scale_factor
}

/// Index of the cell (`0..count`) whose snapped edges contain `pos`.
///
/// Snapped edges stay within half a device pixel of `index * size`, so the
/// unsnapped floor is off by at most one cell.
fn snapped_index_at(pos: f32, size: f32, count: u16, edge: impl Fn(u16) -> f32) -> u16 {
    let max = count.saturating_sub(1);
    let guess = clamp_f32_to_u16(pos / size, 0, max);
    if guess < max && pos >= edge(guess + 1) {
        guess + 1
    } else if guess > 0 && pos < edge(guess) {
        guess - 1
    } else {
        guess
    }
}

#[cfg(test)]
mod tests;
