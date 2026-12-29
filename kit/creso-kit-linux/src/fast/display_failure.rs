//! Tells the application that its windows cannot be shown any more.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::DisplayFailure;
#[cfg(any(feature = "wayland", feature = "x11"))]
use gpui::ForegroundExecutor;
#[cfg(any(feature = "wayland", feature = "x11"))]
use gpui_renderer_wgpu::WgpuRenderer;

use crate::linux::LinuxCommon;

/// Runs the application's callback. `common` must not be borrowed, and no window may be updating.
pub(crate) fn tell(common: &RefCell<LinuxCommon>, failure: DisplayFailure) {
    let callback = common.borrow_mut().callbacks.display_failure.take();
    if let Some(mut callback) = callback {
        callback(failure);
        common
            .borrow_mut()
            .callbacks
            .display_failure
            .get_or_insert(callback);
    }
}

/// Tells about `renderer` giving up, if it just did, once the window is done drawing.
#[cfg(any(feature = "wayland", feature = "x11"))]
pub(crate) fn tell_drawing_failure(
    renderer: Option<&mut WgpuRenderer>,
    executor: &ForegroundExecutor,
    common: impl FnOnce() -> Option<Rc<RefCell<LinuxCommon>>> + 'static,
) {
    let Some(reason) = renderer.and_then(WgpuRenderer::take_drawing_failure) else {
        return;
    };
    executor
        .spawn(async move {
            if let Some(common) = common() {
                tell(&common, DisplayFailure::Drawing(reason));
            }
        })
        .detach();
}
