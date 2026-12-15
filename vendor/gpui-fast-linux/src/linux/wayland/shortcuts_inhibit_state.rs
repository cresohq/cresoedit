// CresoEdit patch: when to request and release keyboard shortcuts inhibitors.
//
// Pure and free of Wayland types, so the rules can be tested on their own
// (`rustc --edition 2024 --test` on this file works, too).
//
// A surface gets an inhibitor when it gains keyboard focus while the feature is on, and keeps it
// until the feature is turned off or the surface is destroyed. The protocol itself limits an
// inhibitor to the time its surface has keyboard focus, so the desktop's shortcuts work again as
// soon as another window is focused. Keeping the inhibitor across focus changes matters on GNOME:
// its permission prompt takes keyboard focus, and destroying the inhibitor on that focus loss
// would cancel the prompt.

/// What to do after a change: destroy the inhibitors of `release`, then request one for
/// `request`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InhibitChange<S> {
    pub release: Vec<S>,
    pub request: Option<S>,
}

impl<S> InhibitChange<S> {
    const fn none() -> Self {
        Self {
            release: Vec::new(),
            request: None,
        }
    }
}

/// Which surfaces hold an inhibitor. `S` identifies a surface.
#[derive(Debug)]
pub(crate) struct InhibitState<S> {
    enabled: bool,
    supported: bool,
    focused: Option<S>,
    held: Vec<S>,
}

impl<S: Clone + PartialEq> InhibitState<S> {
    pub(crate) const fn new(enabled: bool, supported: bool) -> Self {
        Self {
            enabled,
            supported,
            focused: None,
            held: Vec::new(),
        }
    }

    const fn active(&self) -> bool {
        self.enabled && self.supported
    }

    /// The application turned the feature on or off. On: the focused surface gets its inhibitor
    /// at once. Off: every inhibitor is released.
    pub(crate) fn set_enabled(&mut self, enabled: bool) -> InhibitChange<S> {
        self.enabled = enabled;
        if !self.active() {
            return InhibitChange {
                release: std::mem::take(&mut self.held),
                request: None,
            };
        }
        match self.focused.clone() {
            Some(surface) => self.request(surface),
            None => InhibitChange::none(),
        }
    }

    /// `surface` received keyboard focus.
    pub(crate) fn focus_entered(&mut self, surface: S) -> InhibitChange<S> {
        self.focused = Some(surface.clone());
        if self.active() {
            self.request(surface)
        } else {
            InhibitChange::none()
        }
    }

    /// `surface` lost keyboard focus. Its inhibitor stays; the compositor stops applying it.
    pub(crate) fn focus_left(&mut self, surface: &S) {
        if self.focused.as_ref() == Some(surface) {
            self.focused = None;
        }
    }

    /// `surface` is about to be destroyed: release its inhibitor first.
    pub(crate) fn surface_destroyed(&mut self, surface: &S) -> InhibitChange<S> {
        self.focus_left(surface);
        let Some(index) = self.held.iter().position(|held| held == surface) else {
            return InhibitChange::none();
        };
        InhibitChange {
            release: vec![self.held.swap_remove(index)],
            request: None,
        }
    }

    fn request(&mut self, surface: S) -> InhibitChange<S> {
        if self.held.contains(&surface) {
            return InhibitChange::none();
        }
        self.held.push(surface.clone());
        InhibitChange {
            release: Vec::new(),
            request: Some(surface),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{InhibitChange, InhibitState};

    fn change(release: &[u32], request: Option<u32>) -> InhibitChange<u32> {
        InhibitChange {
            release: release.to_vec(),
            request,
        }
    }

    #[test]
    fn nothing_is_requested_while_disabled() {
        let mut state = InhibitState::new(false, true);
        assert_eq!(state.focus_entered(1), change(&[], None));
        state.focus_left(&1);
        assert_eq!(state.surface_destroyed(&1), change(&[], None));
    }

    #[test]
    fn a_focused_surface_requests_once_and_keeps_it_across_focus_changes() {
        let mut state = InhibitState::new(true, true);
        assert_eq!(state.focus_entered(1), change(&[], Some(1)));
        assert_eq!(state.focus_entered(1), change(&[], None));
        // A permission prompt or another app takes the focus: the request stays.
        state.focus_left(&1);
        assert_eq!(state.focus_entered(1), change(&[], None));
    }

    #[test]
    fn turning_it_on_requests_for_the_focused_surface_and_off_releases_all() {
        let mut state = InhibitState::new(false, true);
        assert_eq!(state.focus_entered(1), change(&[], None));
        assert_eq!(state.set_enabled(true), change(&[], Some(1)));
        assert_eq!(state.set_enabled(true), change(&[], None));
        state.focus_left(&1);
        assert_eq!(state.focus_entered(2), change(&[], Some(2)));
        assert_eq!(state.set_enabled(false), change(&[1, 2], None));
        assert_eq!(state.set_enabled(false), change(&[], None));
        assert_eq!(state.focus_entered(1), change(&[], None));
    }

    #[test]
    fn turning_it_on_without_focus_waits_for_the_next_focus() {
        let mut state = InhibitState::new(false, true);
        assert_eq!(state.set_enabled(true), change(&[], None));
        assert_eq!(state.focus_entered(2), change(&[], Some(2)));
    }

    #[test]
    fn a_destroyed_surface_releases_its_inhibitor_only() {
        let mut state = InhibitState::new(true, true);
        assert_eq!(state.focus_entered(1), change(&[], Some(1)));
        state.focus_left(&1);
        assert_eq!(state.focus_entered(2), change(&[], Some(2)));
        assert_eq!(state.surface_destroyed(&2), change(&[2], None));
        assert_eq!(state.surface_destroyed(&2), change(&[], None));
        // Focus was on the destroyed surface; turning it on again requests nothing until a
        // surface is focused.
        assert_eq!(state.set_enabled(true), change(&[], None));
        assert_eq!(state.set_enabled(false), change(&[1], None));
    }

    #[test]
    fn an_unsupported_compositor_never_gets_a_request() {
        let mut state = InhibitState::new(true, false);
        assert_eq!(state.focus_entered(1), change(&[], None));
        assert_eq!(state.set_enabled(true), change(&[], None));
    }
}
