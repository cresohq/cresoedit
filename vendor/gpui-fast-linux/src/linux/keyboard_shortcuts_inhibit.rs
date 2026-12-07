// CresoEdit patch: keyboard shortcuts inhibit.
//! Lets the application ask the compositor to send the focused window every key combination,
//! including the desktop's own shortcuts (Wayland `zwp_keyboard_shortcuts_inhibit_manager_v1`).
//!
//! Call these on the main thread. The inhibitor is held only while one of the application's
//! windows has keyboard focus; nothing is requested while the switch is off.

use std::cell::Cell;

/// Whether the compositor can pass its shortcuts to the application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    /// The Wayland compositor offers the protocol.
    Available,
    /// The Wayland compositor does not offer the protocol.
    Unsupported,
    /// The windows are not on Wayland (X11 or headless), which has no such protocol.
    NotWayland,
}

thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
}

/// Turns the inhibitor on or off. It applies at once when a window is focused, and on every
/// later focus change.
pub fn set_enabled(enabled: bool) {
    if ENABLED.replace(enabled) == enabled {
        return;
    }
    #[cfg(feature = "wayland")]
    crate::linux::wayland::shortcuts_inhibit::enabled_changed();
}

/// Whether the current display connection supports the inhibitor.
pub fn support() -> Support {
    #[cfg(feature = "wayland")]
    if let Some(supported) = crate::linux::wayland::shortcuts_inhibit::support() {
        return if supported {
            Support::Available
        } else {
            Support::Unsupported
        };
    }
    Support::NotWayland
}

/// The application's switch.
#[cfg_attr(not(feature = "wayland"), expect(dead_code))]
pub(crate) fn enabled() -> bool {
    ENABLED.get()
}
