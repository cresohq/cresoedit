//! CresoEdit patch: what a frame is for the tests of this crate.
//!
//! The retained renderer (`gpui-fast`) reuses every view that nothing it read
//! changed, so `window.draw(cx)` alone does not rebuild a view, and a component
//! that asked for another frame has not got it yet.

use gpui::{App, VisualTestContext, Window};

/// Delivers the next frame as the platform does: whoever asked for it is
/// notified, then the window is drawn. Rebuilds nothing else, so a component
/// that forgets to ask for its next frame still fails its test.
pub(crate) fn next_frame(window: &mut Window, cx: &mut App) {
    window.simulate_next_frame(cx);
    window.draw(cx).clear(cx);
}

/// [`next_frame`] from outside the window.
pub(crate) fn draw_next_frame(cx: &mut VisualTestContext) {
    cx.update(next_frame);
}

/// Every quad the last frame painted, including those inside rounded clips.
///
/// GPUI Fast paints the content of a rounded clip into a clip group of its
/// own, whose quads `Window::painted_quads` does not list.
pub(crate) fn painted_quads(window: &Window) -> Vec<gpui::Quad> {
    fn collect(scene: &gpui::Scene, quads: &mut Vec<gpui::Quad>) {
        quads.extend_from_slice(&scene.quads);
        // Clip groups have no tiles; tiled frames are scroll layers.
        for frame in scene.layers.frames.iter().filter(|f| f.tile_size == 0) {
            if let Some(scene) = frame.content.scene() {
                collect(scene, quads);
            }
        }
    }
    let mut quads = Vec::new();
    collect(window.painted_scene(), &mut quads);
    quads
}
