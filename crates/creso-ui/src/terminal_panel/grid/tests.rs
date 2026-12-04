
use super::{
    TerminalGridMetrics, clamp_f32_to_scroll_lines, clamp_f32_to_u16, terminal_canvas_width,
    terminal_panel_chrome_height, terminal_panel_horizontal_padding,
};
use creso_core::{
    DEFAULT_AGENT_DOCK_WIDTH, DEFAULT_SIDEBAR_WIDTH, MIN_TERMINAL_HEIGHT, MIN_UI_SCALE,
};
use creso_terminal::TerminalCellPos;

#[test]
fn bounds_grid_dimensions_and_respects_interface_scale() {
    let metrics = TerminalGridMetrics::from_ui_scale(1.0);
    assert_eq!(metrics.grid_size(0.0, 0.0), (1, 20));
    // (800 - 1px slack) / 7.75 char_w → 103 cols; (400 - 1px) / 17.75 → 22 rows.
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
fn horizontal_padding_matches_panel_layout_constants() {
    // px_2p5 × 2 → 1.25rem = 20px at 100% scale.
    assert!((terminal_panel_horizontal_padding(1.0) - 20.0).abs() < 1e-4);
    assert!((terminal_panel_horizontal_padding(2.0) - 40.0).abs() < 1e-4);
    assert!((terminal_panel_horizontal_padding(f32::NAN) - 20.0).abs() < 1e-4);
}

#[test]
fn canvas_width_subtracts_sidebar_agent_dock_and_padding() {
    // 1280 - 276 sidebar - 6 resizer - 320 dock - 6 resizer - 20 padding = 652.
    let with_both = terminal_canvas_width(
        1280.0,
        1.0,
        true,
        DEFAULT_SIDEBAR_WIDTH,
        true,
        DEFAULT_AGENT_DOCK_WIDTH,
        None,
    );
    assert!((with_both - 652.0).abs() < 1e-3);

    // Without side panels: only horizontal padding.
    let bare = terminal_canvas_width(1280.0, 1.0, false, 0.0, false, 0.0, None);
    assert!((bare - 1260.0).abs() < 1e-3);

    // Painted canvas narrower than the estimate wins (avoids over-counting cols).
    let painted = terminal_canvas_width(1280.0, 1.0, false, 0.0, false, 0.0, Some(900.0));
    assert!((painted - 900.0).abs() < 1e-3);

    // Stale larger painted width must not inflate past the fresh estimate.
    let stale_wide = terminal_canvas_width(
        1280.0,
        1.0,
        true,
        DEFAULT_SIDEBAR_WIDTH,
        false,
        0.0,
        Some(2000.0),
    );
    assert!((stale_wide - (1280.0 - DEFAULT_SIDEBAR_WIDTH - 6.0 - 20.0)).abs() < 1e-3);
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
    // (800 - 1px slack) / 10 → 79 columns.
    assert_eq!(measured.grid_size(800.0, 400.0), (22, 79));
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
