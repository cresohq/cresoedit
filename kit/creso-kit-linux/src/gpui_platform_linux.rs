// Modified by Longbridge for gpui-fast.
// Modified for creso-kit; see kit/ORIGIN.md.
#![cfg(any(target_os = "linux", target_os = "freebsd"))]
mod fast;
mod linux;

// Keyboard shortcuts inhibit, activation with a token from another process, freed memory.
pub use linux::{
    current_platform, external_activation, keyboard_shortcuts_inhibit, linux_platform, memory,
};
