// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! Presents that got no drawable (longbridge/gpui-kit#4418).
//!
//! `CAMetalLayer::nextDrawable` returns nil when all of the layer's drawables
//! are still held by the compositor and none frees up within its timeout
//! (about a second), for example while the window is covered or the window
//! server is busy. Upstream logs the failure and returns, but the frame still
//! counts as presented: the display link pauses when nothing re-renders, and a
//! window whose content did not change stays on the stale frame until
//! something else asks for one.
//!
//! The renderer records the miss here. The macOS window then keeps its display
//! link ticking, and the next tick asks GPUI to present the latest frame again
//! (`RequestFrameOptions::require_presentation`) even if nothing re-rendered.

use std::cell::Cell;

use objc2_core_foundation::CGSize;
use objc2_quartz_core::CAMetalLayer;

use crate::metal_renderer::MetalRenderer;

/// Whether the renderer's last present got no drawable. Held by
/// `MetalRenderer::fast_missed_present`.
#[derive(Default)]
pub(crate) struct MissedPresent {
    missed: Cell<bool>,
    /// The last frame failed, for whatever reason, and that was logged.
    logged: Cell<bool>,
}

impl MissedPresent {
    /// Logs why a frame was not drawn, unless the frame before failed as well.
    pub(crate) fn log_failure(&self, reason: std::fmt::Arguments<'_>) {
        if !self.logged.replace(true) {
            log::error!("a frame was not drawn: {reason}");
        }
    }

    /// The frame was drawn: the next failure is logged again.
    pub(crate) fn drawn(&self) {
        self.logged.set(false);
    }
}

/// Records that `nextDrawable` returned nil for `layer`.
pub(crate) fn no_drawable(missed: &MissedPresent, layer: &CAMetalLayer) {
    note_no_drawable(missed, layer.drawableSize());
}

/// A layer without pixels (a zero-sized window) never gets a drawable, so
/// trying again would only fail again; that is not a miss.
fn note_no_drawable(missed: &MissedPresent, drawable_size: CGSize) {
    missed
        .missed
        .set(drawable_size.width >= 1. && drawable_size.height >= 1.);
}

/// Records that the renderer got a drawable and is presenting this frame.
pub(crate) fn got_drawable(missed: &MissedPresent) {
    missed.missed.set(false);
}

impl MetalRenderer {
    /// Whether the last present got no drawable, so the latest frame has yet
    /// to reach the screen. Stays set until a later present gets a drawable.
    pub fn fast_missed_present(&self) -> bool {
        self.fast_missed_present.missed.get()
    }
}

#[cfg(test)]
mod tests {
    use objc2_core_foundation::CGSize;

    use super::{MissedPresent, got_drawable, note_no_drawable};

    #[test]
    fn a_miss_lasts_until_a_present_gets_a_drawable() {
        let missed = MissedPresent::default();
        assert!(!missed.missed.get());

        note_no_drawable(&missed, CGSize::new(800., 600.));
        assert!(
            missed.missed.get(),
            "a sized layer without a drawable missed"
        );
        note_no_drawable(&missed, CGSize::new(800., 600.));
        assert!(missed.missed.get(), "a second miss keeps it missed");

        got_drawable(&missed);
        assert!(
            !missed.missed.get(),
            "a present with a drawable clears the miss"
        );
    }

    #[test]
    fn a_layer_without_pixels_does_not_miss() {
        let missed = MissedPresent::default();
        note_no_drawable(&missed, CGSize::new(0., 600.));
        assert!(!missed.missed.get());
        note_no_drawable(&missed, CGSize::new(800., 0.));
        assert!(!missed.missed.get());
    }
}
