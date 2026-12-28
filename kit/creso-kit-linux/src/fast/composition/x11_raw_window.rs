// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! The raw handle of an X11 window, which its surface is made for.

use std::{ffi::c_void, num::NonZeroU32, ptr::NonNull};

use raw_window_handle as rwh;
use x11rb::xcb_ffi::XCBConnection;

#[derive(Debug, Clone, Copy)]
pub(crate) struct RawWindow {
    connection: *mut c_void,
    screen_id: usize,
    window_id: u32,
    visual_id: u32,
}

// Safety: The raw pointers in RawWindow point to X11 connection
// which is valid for the window's lifetime. These are used only for
// passing to wgpu which needs Send+Sync for surface creation.
unsafe impl Send for RawWindow {}
unsafe impl Sync for RawWindow {}

impl RawWindow {
    pub(crate) fn new(
        xcb: &XCBConnection,
        screen_id: usize,
        window_id: u32,
        visual_id: u32,
    ) -> Self {
        Self {
            connection: as_raw_xcb_connection::AsRawXcbConnection::as_raw_xcb_connection(xcb)
                as *mut _,
            screen_id,
            window_id,
            visual_id,
        }
    }
}

impl rwh::HasWindowHandle for RawWindow {
    fn window_handle(&self) -> Result<rwh::WindowHandle<'_>, rwh::HandleError> {
        let Some(non_zero) = NonZeroU32::new(self.window_id) else {
            log::error!("RawWindow.window_id zero when getting window handle.");
            return Err(rwh::HandleError::Unavailable);
        };
        let mut handle = rwh::XcbWindowHandle::new(non_zero);
        handle.visual_id = NonZeroU32::new(self.visual_id);
        Ok(unsafe { rwh::WindowHandle::borrow_raw(handle.into()) })
    }
}

impl rwh::HasDisplayHandle for RawWindow {
    fn display_handle(&self) -> Result<rwh::DisplayHandle<'_>, rwh::HandleError> {
        let Some(non_zero) = NonNull::new(self.connection) else {
            log::error!("Null RawWindow.connection when getting display handle.");
            return Err(rwh::HandleError::Unavailable);
        };
        let handle = rwh::XcbDisplayHandle::new(Some(non_zero), self.screen_id as i32);
        Ok(unsafe { rwh::DisplayHandle::borrow_raw(handle.into()) })
    }
}
