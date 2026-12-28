// Modified by Longbridge for gpui-fast.
#![cfg(any(target_os = "linux", target_os = "freebsd"))]
mod fast;
mod linux;

// CresoEdit patch: keyboard shortcuts inhibit, activation with a token from another process.
pub use linux::{
    current_platform, external_activation, keyboard_shortcuts_inhibit, linux_platform,
};
