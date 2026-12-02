//! Image / SVG preview zoom and preview-vs-source mode.

use std::path::Path;

use gpui_kit::{App, ImageSource};

use super::image_tools::ImageEdit;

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

/// Per-document zoom / mode state for the image preview pane.
pub(crate) struct ImageViewerState {
    pub(crate) mode: ImageViewMode,
    /// Multiplier relative to the pane fit size (`1.0` = fill pane with contain).
    pub(crate) zoom: f32,
    pub(crate) edit: Option<ImageEdit>,
}

impl Default for ImageViewerState {
    fn default() -> Self {
        Self {
            mode: ImageViewMode::Preview,
            zoom: 1.0,
            edit: None,
        }
    }
}

impl ImageViewerState {
    const MIN_ZOOM: f32 = 0.25;
    const MAX_ZOOM: f32 = 8.0;
    pub(crate) const ZOOM_STEP: f32 = 0.25;

    const fn clamp_zoom(zoom: f32) -> f32 {
        if !zoom.is_finite() {
            return 1.0;
        }
        zoom.clamp(Self::MIN_ZOOM, Self::MAX_ZOOM)
    }

    pub(crate) fn zoom_in(&mut self) {
        self.zoom = Self::clamp_zoom(self.zoom + Self::ZOOM_STEP);
    }

    pub(crate) fn zoom_out(&mut self) {
        self.zoom = Self::clamp_zoom(self.zoom - Self::ZOOM_STEP);
    }

    /// Applies a signed zoom change (`positive` = zoom in) from scroll / pinch input.
    pub(crate) fn adjust_zoom(&mut self, delta: f32) {
        if !delta.is_finite() || delta == 0.0 {
            return;
        }
        self.zoom = Self::clamp_zoom(self.zoom + delta);
    }

    pub(crate) const fn reset_zoom(&mut self) {
        self.zoom = 1.0;
    }
}
