//! Image / SVG preview zoom and preview-vs-source mode.

use std::path::Path;

use creso_kit::{App, ImageSource};

/// Whether an image/SVG tab shows the visual preview or editable source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ImageViewMode {
    #[default]
    Preview,
    Code,
}

/// Drops GPUI's path-keyed decoded image so the next `img(path)` reads fresh bytes.
///
/// `img(path)` caches by path only. Replacing a file on disk (same path) otherwise keeps showing
/// the old pixels until the process restarts.
pub(crate) fn invalidate_path_image_cache(path: &Path, cx: &mut App) {
    ImageSource::from(path.to_path_buf()).remove_asset(cx);
}

/// The middle of the preview area, where the toolbar buttons zoom.
const CENTER: (f32, f32) = (0.5, 0.5);

/// Per-document zoom / pan / mode state for the image preview pane.
///
/// Positions are fractions of the preview area (`0.0` = left/top edge, `1.0` = right/bottom
/// edge), so they stay valid when the pane is resized or the image is shown in two panes.
pub(crate) struct ImageViewerState {
    pub(crate) mode: ImageViewMode,
    /// Multiplier relative to the pane fit size (`1.0` = fill pane with contain).
    pub(crate) zoom: f32,
    /// How far the image's middle is moved away from the middle of the preview area.
    pub(crate) pan: (f32, f32),
    /// Where the pointer was at the last step of a drag.
    drag: Option<(f32, f32)>,
}

impl Default for ImageViewerState {
    fn default() -> Self {
        Self {
            mode: ImageViewMode::Preview,
            zoom: 1.0,
            pan: (0.0, 0.0),
            drag: None,
        }
    }
}

impl ImageViewerState {
    const MIN_ZOOM: f32 = 0.25;
    const MAX_ZOOM: f32 = 8.0;
    const ZOOM_STEP: f32 = 0.25;
    /// Scrolled pixels that change the zoom by a factor of *e*.
    const SCROLL_PER_E: f32 = 300.0;
    /// Most pixels one scroll event counts for, so a fast wheel does not jump.
    const MAX_SCROLL: f32 = 80.0;

    pub(crate) fn zoom_in(&mut self) {
        self.zoom_to(self.zoom + Self::ZOOM_STEP, CENTER);
    }

    pub(crate) fn zoom_out(&mut self) {
        self.zoom_to(self.zoom - Self::ZOOM_STEP, CENTER);
    }

    /// Zooms by a vertical scroll distance at `anchor`: up (positive) zooms in.
    pub(crate) fn zoom_by_scroll(&mut self, pixels: f32, anchor: (f32, f32)) -> bool {
        let pixels = pixels.clamp(-Self::MAX_SCROLL, Self::MAX_SCROLL);
        self.zoom_to(self.zoom * (pixels / Self::SCROLL_PER_E).exp(), anchor)
    }

    /// Sets the zoom and keeps the image point under `anchor` in place. Returns whether the
    /// view changed.
    pub(crate) fn zoom_to(&mut self, zoom: f32, anchor: (f32, f32)) -> bool {
        if !(zoom.is_finite() && anchor.0.is_finite() && anchor.1.is_finite()) {
            return false;
        }
        let zoom = zoom.clamp(Self::MIN_ZOOM, Self::MAX_ZOOM);
        if (zoom - self.zoom).abs() < f32::EPSILON {
            return false;
        }
        let ratio = zoom / self.zoom;
        let held = |pan: f32, anchor: f32, center: f32| {
            let from_center = anchor - center;
            (pan - from_center).mul_add(ratio, from_center)
        };
        let pan = (
            held(self.pan.0, anchor.0, CENTER.0),
            held(self.pan.1, anchor.1, CENTER.1),
        );
        self.zoom = zoom;
        self.set_pan(pan);
        true
    }

    /// Moves the image by a fraction of the preview area. Returns whether it moved.
    pub(crate) fn pan_by(&mut self, dx: f32, dy: f32) -> bool {
        if !(dx.is_finite() && dy.is_finite()) {
            return false;
        }
        let before = self.pan;
        self.set_pan((before.0 + dx, before.1 + dy));
        self.pan != before
    }

    /// An enlarged image always covers the preview area; a smaller one stays inside it.
    fn set_pan(&mut self, (x, y): (f32, f32)) {
        let limit = (self.zoom - 1.0).abs() / 2.0;
        self.pan = (x.clamp(-limit, limit), y.clamp(-limit, limit));
    }

    pub(crate) const fn start_drag(&mut self, at: (f32, f32)) {
        self.drag = Some(at);
    }

    pub(crate) const fn end_drag(&mut self) {
        self.drag = None;
    }

    /// Moves the image along with the pointer during a drag. Returns whether it moved.
    pub(crate) fn drag_to(&mut self, at: (f32, f32)) -> bool {
        let Some(last) = self.drag.replace(at) else {
            self.drag = None;
            return false;
        };
        self.pan_by(at.0 - last.0, at.1 - last.1)
    }

    pub(crate) const fn reset_zoom(&mut self) {
        self.zoom = 1.0;
        self.pan = (0.0, 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::ImageViewerState;

    /// Where in the image (relative to its middle, at 100%) the view shows at `anchor`.
    fn image_point(state: &ImageViewerState, anchor: (f32, f32)) -> (f32, f32) {
        (
            (anchor.0 - 0.5 - state.pan.0) / state.zoom,
            (anchor.1 - 0.5 - state.pan.1) / state.zoom,
        )
    }

    fn assert_close(a: (f32, f32), b: (f32, f32)) {
        assert!(
            (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4,
            "{a:?} != {b:?}"
        );
    }

    #[test]
    fn scrolling_up_zooms_in_and_back_down_restores() {
        let mut state = ImageViewerState::default();
        assert!(state.zoom_by_scroll(40.0, (0.2, 0.9)));
        assert!(state.zoom > 1.0);
        assert!(state.zoom_by_scroll(-40.0, (0.2, 0.9)));
        assert!((state.zoom - 1.0).abs() < 1e-4);
        assert_close(state.pan, (0.0, 0.0));
    }

    #[test]
    fn the_point_under_the_pointer_stays_in_place() {
        let mut state = ImageViewerState::default();
        for anchor in [(0.1, 0.8), (0.7, 0.3), (1.0, 0.0)] {
            let before = image_point(&state, anchor);
            assert!(state.zoom_by_scroll(60.0, anchor));
            assert_close(image_point(&state, anchor), before);
        }
    }

    #[test]
    fn dragging_follows_the_pointer_up_to_the_edge() {
        let mut state = ImageViewerState::default();
        assert!(!state.drag_to((0.5, 0.5)), "no drag was started");
        state.start_drag((0.5, 0.5));
        assert!(!state.drag_to((0.6, 0.5)), "a fitted image has no room");
        state.zoom_to(2.0, (0.5, 0.5));
        assert!(state.drag_to((0.8, 0.4)));
        assert_close(state.pan, (0.2, -0.1));
        assert!(state.drag_to((3.0, 0.4)));
        assert_close(state.pan, (0.5, -0.1));
        state.end_drag();
        assert!(!state.drag_to((0.0, 0.0)));
        state.reset_zoom();
        assert_close(state.pan, (0.0, 0.0));
    }

    #[test]
    fn zoom_stays_in_range_and_ignores_invalid_input() {
        let mut state = ImageViewerState::default();
        assert!(!state.zoom_to(f32::NAN, (0.5, 0.5)));
        assert!(!state.zoom_to(2.0, (f32::INFINITY, 0.5)));
        state.zoom_to(100.0, (0.0, 0.0));
        assert!((state.zoom - 8.0).abs() < 1e-4);
        assert!(!state.zoom_by_scroll(40.0, (0.0, 0.0)));
        state.zoom_to(0.0, (0.0, 0.0));
        assert!((state.zoom - 0.25).abs() < 1e-4);
        assert!(state.pan.0.abs() <= 0.375 && state.pan.1.abs() <= 0.375);
    }
}
