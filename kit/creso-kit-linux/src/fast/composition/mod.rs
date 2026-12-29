// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
//! What the popups drawn beyond their window (`fast::popup_host`) need from
//! the window they belong to, on Wayland and X11.

#[cfg(feature = "wayland")]
pub(crate) mod wayland;
#[cfg(feature = "wayland")]
pub(crate) mod wayland_raw_window;
#[cfg(feature = "x11")]
pub(crate) mod x11;
#[cfg(feature = "x11")]
pub(crate) mod x11_raw_window;
