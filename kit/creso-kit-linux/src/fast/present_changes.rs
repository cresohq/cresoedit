//! Presenting frames on a `wl_surface`, which shows what it was given until the next buffer.

use gpui::{Scene, WindowVisibility};
use gpui_renderer_wgpu::{Drawn, WgpuRenderer};
use gpui_util::ResultExt as _;
use wayland_client::protocol::wl_surface::WlSurface;

use crate::fast::composition::wayland::raw_window;

/// Draws `scene` on `surface` if that changes anything, and reports only what changed. Commits
/// the surface either way, with what was set on it for this frame, among it the frame callback.
/// Returns whether the surface shows the scene, or will once the callback comes.
pub(crate) fn draw(
    renderer: &mut WgpuRenderer,
    surface: &WlSurface,
    visibility: WindowVisibility,
    scene: &Scene,
) -> bool {
    if renderer.is_hidden() {
        // The window gave its images back (`release_hidden`). It is drawn when it is shown.
        if !visibility.is_visible() {
            surface.commit();
            return true;
        }
        let Some(raw) = raw_window(surface).log_err() else {
            return false;
        };
        if !renderer.restore_hidden(&raw) {
            return false;
        }
    }
    match renderer.draw_changes(scene) {
        Drawn::Presented => true,
        Drawn::Unchanged => {
            surface.commit();
            true
        }
        Drawn::Failed => false,
    }
}
