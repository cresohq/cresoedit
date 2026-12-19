//! What the API key block shows for each state of the stored key: the status line, the input's
//! placeholder, and the button labels. Pure, so it is tested without GPUI.

/// What the form knows about the stored key after the last read or write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyState {
    Stored,
    Missing,
    /// The last read or write failed: the file may hold a broken key, so it can be removed.
    Unknown,
}

/// How the status line is colored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyTone {
    /// Muted text without an icon.
    Neutral,
    /// A success-colored check.
    Saved,
    /// A warning-colored alert.
    Warning,
}

/// Body of the confirmation shown before the key is removed.
pub(crate) const REMOVE_DETAIL: &str = "Chats set to “Use API key” fall back to the account \
     login. You can paste a key again at any time.";

impl KeyState {
    /// The status line, or "Checking…" while a read or write runs.
    pub(crate) const fn status(self, busy: bool) -> &'static str {
        if busy {
            return "Checking…";
        }
        match self {
            Self::Stored => "API key saved",
            Self::Missing => "No API key",
            Self::Unknown => "Saved API key can't be read",
        }
    }

    pub(crate) const fn tone(self, busy: bool) -> KeyTone {
        match self {
            _ if busy => KeyTone::Neutral,
            Self::Stored => KeyTone::Saved,
            Self::Missing => KeyTone::Neutral,
            Self::Unknown => KeyTone::Warning,
        }
    }

    /// Placeholder of the empty, masked key input.
    pub(crate) const fn placeholder(self) -> &'static str {
        match self {
            Self::Stored => "API key saved. Paste a new one to replace it",
            Self::Missing => "Paste an API key (sk-ant-…)",
            Self::Unknown => "Paste an API key to replace the unreadable one",
        }
    }

    /// Label of the button that stores the pasted key.
    pub(crate) const fn confirm_label(self) -> &'static str {
        match self {
            Self::Missing => "Set",
            Self::Stored | Self::Unknown => "Replace",
        }
    }

    /// Whether there is a key (or a broken one) that "Remove key" deletes.
    pub(crate) const fn can_remove(self) -> bool {
        matches!(self, Self::Stored | Self::Unknown)
    }
}

#[cfg(test)]
mod tests {
    use super::{KeyState, KeyTone};

    #[test]
    fn a_saved_key_shows_a_saved_status_and_replace() {
        let state = KeyState::Stored;
        assert_eq!(state.status(false), "API key saved");
        assert_eq!(state.tone(false), KeyTone::Saved);
        assert_eq!(state.confirm_label(), "Replace");
        assert!(state.placeholder().contains("replace"));
        assert!(state.can_remove());
    }

    #[test]
    fn without_a_key_the_form_asks_for_one() {
        let state = KeyState::Missing;
        assert_eq!(state.status(false), "No API key");
        assert_eq!(state.tone(false), KeyTone::Neutral);
        assert_eq!(state.confirm_label(), "Set");
        assert_eq!(state.placeholder(), "Paste an API key (sk-ant-…)");
        assert!(!state.can_remove());
    }

    #[test]
    fn an_unreadable_key_warns_and_can_be_replaced_or_removed() {
        let state = KeyState::Unknown;
        assert_eq!(state.tone(false), KeyTone::Warning);
        assert_eq!(state.confirm_label(), "Replace");
        assert!(state.can_remove());
    }

    #[test]
    fn busy_shows_checking_in_a_neutral_tone_for_every_state() {
        for state in [KeyState::Stored, KeyState::Missing, KeyState::Unknown] {
            assert_eq!(state.status(true), "Checking…");
            assert_eq!(state.tone(true), KeyTone::Neutral);
        }
    }
}
