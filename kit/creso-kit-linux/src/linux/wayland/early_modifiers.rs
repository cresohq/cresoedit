// CresoEdit patch: keyboard events that arrive before the keymap (#610).
//
// Pure and free of Wayland and xkb types, so the rules can be tested on their own
// (`rustc --edition 2024 --test` on this file works, too).
//
// A compositor normally sends `wl_keyboard.keymap` before any modifiers or keys. Some setups do
// not (headless sway after `wtype` created virtual keyboards). Upstream unwrapped the missing
// keymap and crashed. Now a modifiers event without a keymap is kept and applied once the keymap
// arrives, so Shift, Ctrl and Caps Lock are right from the first key; a key without a keymap is
// dropped, as there is no way to tell which character it is.

/// The arguments of a `wl_keyboard.modifiers` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ModifierMask {
    pub depressed: u32,
    pub latched: u32,
    pub locked: u32,
    pub group: u32,
}

/// Remembers the modifiers that arrived before the keymap.
#[derive(Debug, Default)]
pub(crate) struct EarlyModifiers {
    pending: Option<ModifierMask>,
}

impl EarlyModifiers {
    /// A modifiers event arrived while there is no keymap. Only the latest mask is kept, as each
    /// event carries the full modifier state.
    pub(crate) fn keep(&mut self, mask: ModifierMask) {
        self.pending = Some(mask);
    }

    /// A usable keymap arrived. Returns the mask that came before it, once.
    pub(crate) fn keymap_arrived(&mut self) -> Option<ModifierMask> {
        self.pending.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIFT_AND_CAPS: ModifierMask = ModifierMask {
        depressed: 1,
        latched: 0,
        locked: 2,
        group: 0,
    };
    const SECOND_LAYOUT: ModifierMask = ModifierMask {
        depressed: 0,
        latched: 0,
        locked: 0,
        group: 1,
    };

    #[test]
    fn modifiers_before_the_keymap_are_applied_when_it_arrives() {
        let mut early = EarlyModifiers::default();
        early.keep(SHIFT_AND_CAPS);
        assert_eq!(early.keymap_arrived(), Some(SHIFT_AND_CAPS));
        // Only once: a later keymap (layout change) starts from the compositor's next event.
        assert_eq!(early.keymap_arrived(), None);
    }

    #[test]
    fn only_the_latest_early_modifiers_are_kept() {
        let mut early = EarlyModifiers::default();
        early.keep(SHIFT_AND_CAPS);
        early.keep(SECOND_LAYOUT);
        assert_eq!(early.keymap_arrived(), Some(SECOND_LAYOUT));
    }

    #[test]
    fn a_keymap_without_early_modifiers_applies_nothing() {
        assert_eq!(EarlyModifiers::default().keymap_arrived(), None);
    }
}
