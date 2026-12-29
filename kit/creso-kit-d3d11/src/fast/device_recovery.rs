// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! Keeps a window alive when its renderer fails to resize or to recover from a lost device.
//!
//! Upstream treats any failed resize as a lost device, and panics when a window's renderer
//! cannot be rebuilt on the devices the session recreated. Both crash in the field:
//!
//! - a resize that runs out of memory (`E_OUTOFMEMORY`) on a healthy device invalidates the
//!   devices, and the rebuild then allocates the same size and fails the same way;
//! - after a GPU reset (`DXGI_ERROR_DEVICE_RESET`), the renderer's retries all reuse the one set
//!   of devices the session recreated, which a driver still recovering may lose again.
//!
//! So a resize is retried at the next frame unless the device is lost, a failed rebuild asks the
//! session's device monitor for new devices again, and a renderer left without its devices or
//! render target skips drawing instead of unwrapping them. After a few failed rebuilds the window
//! tells the application, and goes on trying.
//!
//! The window side (frame requests, the `WM_GPUI_GPU_DEVICE_LOST` handler) lives in
//! `gpui_windows::fast::device_recovery`.

use std::sync::atomic::Ordering;

use gpui::{DevicePixels, Scene, Size, WindowBackgroundAppearance};

use crate::{D3D11Renderer, D3D11Session};

/// How many times in a row a window asks for new devices before it tells the application.
const MAX_FAILED_RECOVERIES: u32 = 5;

#[derive(Default)]
pub struct RecoveryState {
    /// Rebuilds that failed since the window last recovered.
    failed_recoveries: u32,
    /// Why the renderer cannot draw, until the window tells the application.
    failure: Option<String>,
    /// The last frame could not be drawn, and that was logged.
    draw_failed: bool,
    /// The size a failed resize left the renderer without buffers for.
    pending_resize: Option<Size<DevicePixels>>,
}

impl RecoveryState {
    fn recovered(&mut self) {
        *self = Self::default();
    }

    /// Counts a failed rebuild. Logs the first one and the one that is told to the application.
    fn failed(&mut self, error: &str) {
        self.failed_recoveries = self.failed_recoveries.saturating_add(1);
        match self.failed_recoveries {
            1 => log::error!("Failed to recover renderer from lost device, trying again: {error}"),
            MAX_FAILED_RECOVERIES => {
                log::error!("The window cannot be drawn, still trying: {error}");
                self.failure = Some(error.to_owned());
            }
            _ => {}
        }
    }
}

/// Forwarded to by `D3D11Renderer::resize`: invalidates the devices only when the resize
/// failed because the device is lost, and otherwise keeps the size to retry at the next frame.
pub(crate) fn resize(renderer: &mut D3D11Renderer, size: Size<DevicePixels>) {
    if renderer.fast_recovery.pending_resize.is_some() {
        // `try_resize` skips the size it already holds, and it records the size before resizing.
        renderer.width = 0;
    }
    let Err(error) = renderer.try_resize(size) else {
        renderer.fast_recovery.pending_resize = None;
        return;
    };
    if is_device_lost(renderer) {
        log::error!("Failed to resize renderer, invalidating devices: {error:#}");
        renderer.fast_recovery.pending_resize = None;
        renderer.invalidate_devices.store(true, Ordering::Release);
    } else {
        let pending = renderer.fast_recovery.pending_resize.replace(size);
        if pending != Some(size) {
            log::error!(
                "Failed to resize renderer to {}x{}, retrying at the next frame: {error:#}",
                size.width.0,
                size.height.0
            );
        }
    }
}

/// Retries a resize that failed; called before drawing a frame.
pub fn retry_resize(renderer: &mut D3D11Renderer) {
    if let Some(size) = renderer.fast_recovery.pending_resize {
        resize(renderer, size);
    }
}

/// Rebuilds the renderer on the session's new devices, and returns whether it can draw again.
/// A failed rebuild asks the device monitor for new devices again, which waits before it makes
/// them.
pub fn recover(session: &D3D11Session, renderer: &mut D3D11Renderer) -> bool {
    let Err(error) = session.recover_renderer(renderer) else {
        renderer.fast_recovery.recovered();
        return true;
    };
    let device_lost = unsafe { session.devices.device.GetDeviceRemovedReason() }.err();
    renderer
        .fast_recovery
        .failed(&format!("{error:#}, new device lost: {device_lost:?}"));
    renderer.invalidate_devices.store(true, Ordering::Release);
    false
}

/// Draws `scene`, logging only the first of several failures in a row.
pub fn draw(renderer: &mut D3D11Renderer, scene: &Scene, background: WindowBackgroundAppearance) {
    let drawn = renderer.draw(scene, background);
    let failed = drawn.is_err();
    if let Err(error) = drawn
        && !renderer.fast_recovery.draw_failed
    {
        log::error!("a frame was not drawn: {error:#}");
    }
    renderer.fast_recovery.draw_failed = failed;
}

/// Why nothing can be drawn, once, after several attempts failed.
pub fn take_failure(renderer: &mut D3D11Renderer) -> Option<String> {
    renderer.fast_recovery.failure.take()
}

/// Whether the renderer has the devices and the render target a frame draws with: a failed
/// rebuild or resize leaves it without them until it recovers.
pub fn can_draw(renderer: &D3D11Renderer) -> bool {
    renderer.devices.is_some()
        && renderer
            .resources
            .as_ref()
            .is_some_and(|resources| resources.render_target_view.is_some())
}

fn is_device_lost(renderer: &D3D11Renderer) -> bool {
    renderer
        .devices
        .as_ref()
        .is_none_or(|devices| unsafe { devices.device.GetDeviceRemovedReason() }.is_err())
}

#[cfg(test)]
mod tests {
    use super::{MAX_FAILED_RECOVERIES, RecoveryState};

    #[test]
    fn a_window_that_cannot_recover_says_so_once_and_goes_on() {
        let mut state = RecoveryState::default();
        for attempt in 1..=3 * MAX_FAILED_RECOVERIES {
            state.failed("no device");
            let told = state.failure.take().is_some();
            assert_eq!(told, attempt == MAX_FAILED_RECOVERIES, "attempt {attempt}");
        }
        state.recovered();
        assert_eq!(state.failed_recoveries, 0);
    }
}
