//! Linux, macOS shortcut style: help for Mac keyboards, and "Capture desktop shortcuts", which
//! asks the Wayland compositor to send its own Super shortcuts to a focused CresoEdit window.
//!
//! The platform layer (`gpui_platform_linux::keyboard_shortcuts_inhibit`) requests the inhibitor when
//! a window gains keyboard focus and releases it when the window loses focus. This module only
//! decides whether the switch is on and holds the feature's user-visible strings.

use creso_core::{AppConfig, ShortcutStyle};

/// The start of the hint, shared by Settings and the onboarding step.
macro_rules! mac_keyboard_hint {
    () => {
        "The Super key acts as Cmd. If Cmd acts like Alt on a Mac keyboard, switch the keyboard \
         to its macOS mode or turn on “Swap Alt and Super” in your keyboard settings. Shortcuts \
         your desktop puts on Super win"
    };
}

/// Hint under the Shortcut style row in Settings, above the capture row.
pub(crate) const SETTINGS_HINT: &str = concat!(
    mac_keyboard_hint!(),
    " unless “Capture desktop shortcuts” below is on."
);

/// Hint in the onboarding shortcut step, which has no capture row.
pub(crate) const ONBOARDING_HINT: &str = concat!(
    mac_keyboard_hint!(),
    " unless you turn on “Capture desktop shortcuts” in Settings → Keyboard Shortcuts."
);

/// Title of the capture row.
pub(crate) const CAPTURE_TITLE: &str = "Capture desktop shortcuts";

const CAPTURE_DESCRIPTION: &str = "While CresoEdit is focused, it gets every key combination, \
    including desktop shortcuts such as Super+Tab. Click another window to give them back \
    (GNOME also does so on Super+Esc).";

const UNSUPPORTED_DESCRIPTION: &str =
    "Not available: your desktop does not let apps capture its shortcuts.";

const NOT_WAYLAND_DESCRIPTION: &str =
    "Wayland only: this X11 session cannot pass desktop shortcuts to an app.";

/// Whether the display connection can pass the desktop's shortcuts to CresoEdit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    all(not(target_os = "linux"), not(test)),
    expect(dead_code, reason = "only the Linux platform layer reports support")
)]
pub(crate) enum CaptureSupport {
    Available,
    /// Wayland, but the compositor lacks `zwp_keyboard_shortcuts_inhibit_manager_v1`.
    Unsupported,
    /// X11, headless, or not Linux.
    NotWayland,
}

/// What the capture row shows: its description, and whether its switch can be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CaptureRow {
    pub(crate) description: &'static str,
    pub(crate) enabled: bool,
}

/// The capture row for `support`: disabled with a short reason when capturing cannot work.
pub(crate) const fn capture_row(support: CaptureSupport) -> CaptureRow {
    match support {
        CaptureSupport::Available => CaptureRow {
            description: CAPTURE_DESCRIPTION,
            enabled: true,
        },
        CaptureSupport::Unsupported => CaptureRow {
            description: UNSUPPORTED_DESCRIPTION,
            enabled: false,
        },
        CaptureSupport::NotWayland => CaptureRow {
            description: NOT_WAYLAND_DESCRIPTION,
            enabled: false,
        },
    }
}

/// Whether the Mac keyboard hint and the capture row belong on screen: Linux with the macOS style.
pub(crate) fn mac_keyboard_help_visible(is_macos: bool, style: ShortcutStyle) -> bool {
    !is_macos && style == ShortcutStyle::Macos
}

/// Whether the compositor should be asked to pass its shortcuts: only with the macOS style, so
/// switching to the Linux style releases them.
pub(crate) fn capture_wanted(style: ShortcutStyle, setting: bool) -> bool {
    setting && style == ShortcutStyle::Macos
}

/// The current display connection's support.
#[cfg(target_os = "linux")]
pub(crate) fn current_support() -> CaptureSupport {
    use gpui_platform_linux::keyboard_shortcuts_inhibit::{Support, support};
    match support() {
        Support::Available => CaptureSupport::Available,
        Support::Unsupported => CaptureSupport::Unsupported,
        Support::NotWayland => CaptureSupport::NotWayland,
    }
}

/// The current display connection's support: none outside Linux.
#[cfg(not(target_os = "linux"))]
pub(crate) const fn current_support() -> CaptureSupport {
    CaptureSupport::NotWayland
}

/// Hands the switch of `config` to the platform layer. Cheap and idempotent: the platform only
/// acts when the value changes, and does nothing while it is off.
pub(crate) fn apply(config: &AppConfig) {
    let wanted = capture_wanted(config.shortcut_style, config.capture_desktop_shortcuts);
    #[cfg(target_os = "linux")]
    gpui_platform_linux::keyboard_shortcuts_inhibit::set_enabled(wanted);
    #[cfg(not(target_os = "linux"))]
    let _ = wanted;
}

#[cfg(test)]
mod tests {
    use creso_core::ShortcutStyle;

    use super::{
        CaptureSupport, ONBOARDING_HINT, SETTINGS_HINT, capture_row, capture_wanted,
        mac_keyboard_help_visible,
    };

    #[test]
    fn capture_needs_the_setting_and_the_macos_style() {
        assert!(capture_wanted(ShortcutStyle::Macos, true));
        assert!(!capture_wanted(ShortcutStyle::Macos, false));
        assert!(!capture_wanted(ShortcutStyle::Linux, true));
        assert!(!capture_wanted(ShortcutStyle::Linux, false));
    }

    #[test]
    fn help_shows_on_linux_with_the_macos_style_only() {
        assert!(mac_keyboard_help_visible(false, ShortcutStyle::Macos));
        assert!(!mac_keyboard_help_visible(false, ShortcutStyle::Linux));
        assert!(!mac_keyboard_help_visible(true, ShortcutStyle::Macos));
    }

    #[test]
    fn the_row_is_disabled_with_a_reason_where_capturing_cannot_work() {
        let available = capture_row(CaptureSupport::Available);
        assert!(available.enabled);
        assert!(available.description.contains("Super+Tab"));
        assert!(available.description.contains("Click another window"));

        let unsupported = capture_row(CaptureSupport::Unsupported);
        assert!(!unsupported.enabled);
        assert!(unsupported.description.starts_with("Not available"));

        let x11 = capture_row(CaptureSupport::NotWayland);
        assert!(!x11.enabled);
        assert!(x11.description.starts_with("Wayland only"));
    }

    #[test]
    fn hints_explain_cmd_swap_and_the_capture_setting() {
        for hint in [SETTINGS_HINT, ONBOARDING_HINT] {
            assert!(hint.starts_with("The Super key acts as Cmd."));
            assert!(hint.contains("macOS mode"));
            assert!(hint.contains("Swap Alt and Super"));
            assert!(hint.contains("Capture desktop shortcuts"));
            assert!(!hint.contains("  "), "{hint}");
        }
        assert!(SETTINGS_HINT.ends_with("below is on."));
        assert!(ONBOARDING_HINT.ends_with("Settings → Keyboard Shortcuts."));
    }
}
