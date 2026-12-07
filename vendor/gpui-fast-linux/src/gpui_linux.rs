// Modified by Longbridge for gpui-fast.
#![cfg(any(target_os = "linux", target_os = "freebsd"))]
mod fast;
mod linux;

// CresoEdit patch: keyboard shortcuts inhibit.
pub use linux::{current_platform, keyboard_shortcuts_inhibit, linux_platform};
