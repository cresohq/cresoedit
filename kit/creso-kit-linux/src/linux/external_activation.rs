// CresoEdit patch: activation with a token from another process.
//! Lets the application bring a window to the front with the activation token of another of its
//! processes.
//!
//! A launcher (file manager, app menu) gives the process it starts an `XDG_ACTIVATION_TOKEN`
//! (Wayland) or a `DESKTOP_STARTUP_ID` (X11). When that process hands its launch over to an
//! instance that already runs, only that instance has windows, so the token has to be used there:
//! without it, compositors with focus stealing prevention (GNOME Shell) keep the window behind.
//!
//! Call [`set_pending`] on the main thread right before activating or opening a window, and
//! [`set_pending`] with `None` afterwards. The next `Window::activate_window` (or the next new
//! window on Wayland) uses the token instead of asking for a new one.

use std::cell::RefCell;

/// The tokens a launcher gave to another process of the application.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExternalActivation {
    /// The `XDG_ACTIVATION_TOKEN` of the launch (Wayland).
    pub xdg_activation_token: Option<String>,
    /// The `DESKTOP_STARTUP_ID` of the launch (X11 startup notification).
    pub desktop_startup_id: Option<String>,
}

thread_local! {
    static PENDING: RefCell<Option<ExternalActivation>> = const { RefCell::new(None) };
}

/// Sets the tokens for the next activation, or drops unused ones with `None`.
pub fn set_pending(activation: Option<ExternalActivation>) {
    PENDING.with_borrow_mut(|pending| *pending = activation);
}

/// Takes the pending Wayland token. A token can be used once.
#[cfg_attr(all(not(test), not(feature = "wayland")), expect(dead_code))]
pub(crate) fn take_xdg_activation_token() -> Option<String> {
    PENDING.with_borrow_mut(|pending| {
        pending
            .as_mut()
            .and_then(|pending| pending.xdg_activation_token.take())
            .filter(|token| !token.is_empty())
    })
}

/// Takes the pending X11 startup id and returns the time of the user action it carries.
#[cfg_attr(all(not(test), not(feature = "x11")), expect(dead_code))]
pub(crate) fn take_startup_time() -> Option<u32> {
    PENDING.with_borrow_mut(|pending| {
        pending
            .as_mut()
            .and_then(|pending| pending.desktop_startup_id.take())
            .and_then(|id| startup_time(&id))
    })
}

/// The X server time at the end of a startup id (`…_TIME<time>`), as the startup notification
/// specification describes it. `None` without one, or for time `0`.
fn startup_time(startup_id: &str) -> Option<u32> {
    let (_, time) = startup_id.rsplit_once("_TIME")?;
    time.parse::<u32>().ok().filter(|time| *time != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_startup_time_is_read_from_the_end_of_the_id() {
        assert_eq!(
            startup_time("nautilus-1234-host-cresoedit-0_TIME98765"),
            Some(98765)
        );
        assert_eq!(startup_time("a_TIME1_TIME42"), Some(42));
        assert_eq!(startup_time("without-time"), None);
        assert_eq!(startup_time("x_TIME"), None);
        assert_eq!(startup_time("x_TIME0"), None);
        assert_eq!(startup_time("x_TIME12abc"), None);
    }

    #[test]
    fn pending_tokens_are_used_once_and_can_be_dropped() {
        set_pending(Some(ExternalActivation {
            xdg_activation_token: Some(String::from("token")),
            desktop_startup_id: Some(String::from("id_TIME7")),
        }));
        assert_eq!(take_xdg_activation_token().as_deref(), Some("token"));
        assert_eq!(take_xdg_activation_token(), None);
        assert_eq!(take_startup_time(), Some(7));
        assert_eq!(take_startup_time(), None);

        set_pending(Some(ExternalActivation {
            xdg_activation_token: Some(String::from("unused")),
            desktop_startup_id: None,
        }));
        set_pending(None);
        assert_eq!(take_xdg_activation_token(), None);
    }
}
