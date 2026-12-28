//! Window placement: capturing geometry for the session and choosing where a new or restored
//! window opens (saved position, cascade from the active window, or centered).

use creso_core::{
    DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
    WindowGeometry, WindowMode,
};
use creso_kit::{
    App, Bounds, DisplayId, Pixels, Window, WindowBounds, WindowOptions, point, px, size,
};

use super::AppState;

/// Pixel cascade offset applied when opening an additional window on top of an existing one.
const WINDOW_CASCADE_OFFSET_PX: f32 = 28.0;
/// Minimum visible overlap (in logical pixels) required to accept restored window coordinates on a display.
const MIN_VISIBLE_OVERLAP_X: f32 = 120.0;
const MIN_VISIBLE_OVERLAP_Y: f32 = 80.0;

/// Captures a window's logical bounds, mode, and display UUID for session persistence.
pub(crate) fn capture_window_geometry(window: &Window, cx: &App) -> WindowGeometry {
    let raw = window.window_bounds();
    let (mode, bounds) = match raw {
        WindowBounds::Windowed(bounds) => (WindowMode::Windowed, bounds),
        WindowBounds::Maximized(bounds) => (WindowMode::Maximized, bounds),
        WindowBounds::Fullscreen(bounds) => (WindowMode::Fullscreen, bounds),
    };
    let display_uuid = window
        .display(cx)
        .and_then(|display| display.uuid().ok())
        .map(|uuid| uuid.to_string());

    WindowGeometry {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        width: f32::from(bounds.size.width).max(MIN_WINDOW_WIDTH),
        height: f32::from(bounds.size.height).max(MIN_WINDOW_HEIGHT),
        mode,
        display_uuid,
    }
}

pub(super) fn resolve_window_options(saved: Option<&WindowGeometry>, cx: &App) -> WindowOptions {
    if let Some(geometry) = saved.and_then(WindowGeometry::sanitized)
        && let Some((display_id, window_bounds)) = resolve_saved_placement(&geometry, cx)
    {
        return WindowOptions {
            window_bounds: Some(window_bounds),
            display_id,
            ..crate::window_chrome::base_window_options()
        };
    }

    // New window without saved geometry: cascade from active/most-recent window if one is open.
    let reference = reference_window_geometry(cx);
    if let Some((display_id, bounds)) = cascaded_window_bounds(reference.as_ref(), cx) {
        return WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            ..crate::window_chrome::base_window_options()
        };
    }

    let bounds = Bounds::centered(
        None,
        size(px(DEFAULT_WINDOW_WIDTH), px(DEFAULT_WINDOW_HEIGHT)),
        cx,
    );
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..crate::window_chrome::base_window_options()
    }
}

fn find_display_by_uuid(uuid: &str, cx: &App) -> Option<(DisplayId, Bounds<Pixels>)> {
    cx.displays().into_iter().find_map(|display| {
        let candidate = display.uuid().ok()?.to_string();
        if candidate == uuid {
            Some((display.id(), display.bounds()))
        } else {
            None
        }
    })
}

/// The display named by `display_uuid`, falling back to the primary display.
fn target_display(display_uuid: Option<&str>, cx: &App) -> Option<(DisplayId, Bounds<Pixels>)> {
    display_uuid
        .and_then(|uuid| find_display_by_uuid(uuid, cx))
        .or_else(|| {
            cx.primary_display()
                .map(|display| (display.id(), display.bounds()))
        })
}

fn display_size(bounds: Bounds<Pixels>) -> (f32, f32) {
    (f32::from(bounds.size.width), f32::from(bounds.size.height))
}

fn resolve_saved_placement(
    geometry: &WindowGeometry,
    cx: &App,
) -> Option<(Option<DisplayId>, WindowBounds)> {
    let (display_id, display_bounds) = target_display(geometry.display_uuid.as_deref(), cx)?;
    let (disp_w, disp_h) = display_size(display_bounds);
    let (width, height) = fit_size(geometry.width, geometry.height, disp_w, disp_h);

    let rect = if is_visible_enough(geometry.x, geometry.y, width, height, disp_w, disp_h) {
        Bounds::new(
            point(px(geometry.x), px(geometry.y)),
            size(px(width), px(height)),
        )
    } else {
        Bounds::centered(Some(display_id), size(px(width), px(height)), cx)
    };

    let window_bounds = match geometry.mode {
        WindowMode::Windowed => WindowBounds::Windowed(rect),
        WindowMode::Maximized => WindowBounds::Maximized(rect),
        WindowMode::Fullscreen => WindowBounds::Fullscreen(rect),
    };
    Some((Some(display_id), window_bounds))
}

fn reference_window_geometry(cx: &App) -> Option<WindowGeometry> {
    if !cx.has_global::<AppState>() {
        return None;
    }
    let active_id = cx.active_window().map(|handle| handle.window_id());
    let state = cx.global::<AppState>();
    if let Some(id) = active_id
        && let Some(geom) = state
            .windows
            .iter()
            .find(|tracked| tracked.window_id == id)
            .and_then(|tracked| tracked.last_snapshot.geometry.clone())
    {
        return Some(geom);
    }
    state
        .windows
        .last()
        .and_then(|tracked| tracked.last_snapshot.geometry.clone())
}

fn cascaded_window_bounds(
    reference: Option<&WindowGeometry>,
    cx: &App,
) -> Option<(Option<DisplayId>, Bounds<Pixels>)> {
    let ref_geom = reference?.sanitized()?;
    let (display_id, display_bounds) = target_display(ref_geom.display_uuid.as_deref(), cx)?;
    let (disp_w, disp_h) = display_size(display_bounds);
    let (width, height) = fit_size(ref_geom.width, ref_geom.height, disp_w, disp_h);
    let (next_x, next_y) = cascade_origin(ref_geom.x, ref_geom.y, width, height, disp_w, disp_h);

    Some((
        Some(display_id),
        Bounds::new(point(px(next_x), px(next_y)), size(px(width), px(height))),
    ))
}

/// Clamps a window size to the display, never below the minimum window size.
const fn fit_size(width: f32, height: f32, disp_w: f32, disp_h: f32) -> (f32, f32) {
    (
        width.clamp(MIN_WINDOW_WIDTH, disp_w.max(MIN_WINDOW_WIDTH)),
        height.clamp(MIN_WINDOW_HEIGHT, disp_h.max(MIN_WINDOW_HEIGHT)),
    )
}

/// Whether a window at (`x`, `y`) shows enough of itself on the display to keep its position.
const fn is_visible_enough(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    disp_w: f32,
    disp_h: f32,
) -> bool {
    let overlap_x = (x + width).min(disp_w) - x.max(0.0);
    let overlap_y = (y + height).min(disp_h) - y.max(0.0);
    overlap_x >= MIN_VISIBLE_OVERLAP_X && overlap_y >= MIN_VISIBLE_OVERLAP_Y
}

/// Origin of a window cascaded from one at (`ref_x`, `ref_y`), pulled back when it would leave
/// the display.
const fn cascade_origin(
    ref_x: f32,
    ref_y: f32,
    width: f32,
    height: f32,
    disp_w: f32,
    disp_h: f32,
) -> (f32, f32) {
    let mut next_x = ref_x + WINDOW_CASCADE_OFFSET_PX;
    let mut next_y = ref_y + WINDOW_CASCADE_OFFSET_PX;
    if next_x + width > disp_w {
        next_x = (disp_w - width).clamp(0.0, WINDOW_CASCADE_OFFSET_PX * 2.0);
    }
    if next_y + height > disp_h {
        next_y = (disp_h - height).clamp(0.0, WINDOW_CASCADE_OFFSET_PX * 2.0);
    }
    (next_x, next_y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_size_clamps_to_display_and_minimum() {
        assert_eq!(fit_size(5000.0, 4000.0, 1920.0, 1080.0), (1920.0, 1080.0));
        assert_eq!(
            fit_size(10.0, 10.0, 1920.0, 1080.0),
            (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)
        );
        // A display smaller than the minimum still yields the minimum size.
        assert_eq!(
            fit_size(5000.0, 5000.0, 100.0, 100.0),
            (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)
        );
    }

    #[test]
    fn visible_window_keeps_its_position() {
        assert!(is_visible_enough(
            100.0, 100.0, 800.0, 600.0, 1920.0, 1080.0
        ));
        // Mostly off the right edge: only 100 px remain visible.
        assert!(!is_visible_enough(
            1820.0, 100.0, 800.0, 600.0, 1920.0, 1080.0
        ));
        // Mostly above the top edge: only 50 px remain visible.
        assert!(!is_visible_enough(
            100.0, -550.0, 800.0, 600.0, 1920.0, 1080.0
        ));
        // Exactly the minimum overlap counts as visible.
        assert!(is_visible_enough(
            1800.0, 1000.0, 800.0, 600.0, 1920.0, 1080.0
        ));
    }

    #[test]
    fn cascade_offsets_from_the_reference_window() {
        assert_eq!(
            cascade_origin(100.0, 50.0, 800.0, 600.0, 1920.0, 1080.0),
            (128.0, 78.0)
        );
    }

    #[test]
    fn cascade_pulls_back_at_display_edges() {
        // Right and bottom edges overflow: pulled back, capped at twice the offset.
        assert_eq!(
            cascade_origin(1100.0, 460.0, 800.0, 600.0, 1920.0, 1080.0),
            (56.0, 56.0)
        );
        // Window as large as the display: placed at the origin.
        assert_eq!(
            cascade_origin(0.0, 0.0, 1920.0, 1080.0, 1920.0, 1080.0),
            (0.0, 0.0)
        );
    }
}
