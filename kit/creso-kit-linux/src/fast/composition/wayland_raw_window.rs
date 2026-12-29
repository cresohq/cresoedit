// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! The raw handle of a Wayland surface, which its renderer's surface is made for.

use std::{ffi::c_void, ptr::NonNull};

use anyhow::Context as _;
use raw_window_handle as rwh;
use wayland_client::{Proxy as _, protocol::wl_surface};

#[derive(Debug, Clone, Copy)]
pub(crate) struct RawWindow {
    window: *mut c_void,
    display: *mut c_void,
}

// Safety: The raw pointers in RawWindow point to Wayland surface/display
// which are valid for the window's lifetime. These are used only for
// passing to wgpu which needs Send+Sync for surface creation.
unsafe impl Send for RawWindow {}
unsafe impl Sync for RawWindow {}

impl rwh::HasWindowHandle for RawWindow {
    fn window_handle(&self) -> Result<rwh::WindowHandle<'_>, rwh::HandleError> {
        let window = NonNull::new(self.window).ok_or(rwh::HandleError::Unavailable)?;
        let handle = rwh::WaylandWindowHandle::new(window);
        Ok(unsafe { rwh::WindowHandle::borrow_raw(handle.into()) })
    }
}

impl rwh::HasDisplayHandle for RawWindow {
    fn display_handle(&self) -> Result<rwh::DisplayHandle<'_>, rwh::HandleError> {
        let display = NonNull::new(self.display).ok_or(rwh::HandleError::Unavailable)?;
        let handle = rwh::WaylandDisplayHandle::new(display);
        Ok(unsafe { rwh::DisplayHandle::borrow_raw(handle.into()) })
    }
}

/// The handle of `surface`, as long as the connection is open.
pub(crate) fn raw_window(surface: &wl_surface::WlSurface) -> anyhow::Result<RawWindow> {
    Ok(RawWindow {
        window: surface.id().as_ptr().cast::<c_void>(),
        display: surface
            .backend()
            .upgrade()
            .context("Wayland connection closed")?
            .display_ptr()
            .cast::<c_void>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rwh::{HasDisplayHandle as _, HasWindowHandle as _};

    #[test]
    fn a_surface_that_is_gone_has_no_handle() {
        let gone = RawWindow {
            window: std::ptr::null_mut(),
            display: std::ptr::null_mut(),
        };
        assert!(gone.window_handle().is_err());
        assert!(gone.display_handle().is_err());
    }
}
