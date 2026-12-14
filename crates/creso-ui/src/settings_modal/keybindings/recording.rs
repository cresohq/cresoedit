//! Recording a key in Settings → Shortcuts: which badge records, and what a key press does.

use gpui_kit::Keystroke;

use crate::actions::KeyEdit;

/// The key of an action that a recording replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeySlot {
    /// The key at this index of the action's keys (its badge was clicked).
    Key(usize),
    /// A further key (the row's "+" was clicked).
    New,
}

/// A row of Settings → Shortcuts: a built-in shortcut or an extension command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShortcutId {
    /// [`crate::actions::ShortcutSpec::id`].
    BuiltIn(&'static str),
    /// [`crate::actions::ExtensionShortcut::id`].
    Extension(String),
}

impl ShortcutId {
    /// The key of the row in `[keybindings]`.
    pub(crate) fn key(&self) -> &str {
        match self {
            Self::BuiltIn(id) => id,
            Self::Extension(id) => id,
        }
    }
}

/// The badge that records the next key press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShortcutRecording {
    pub(crate) action_id: ShortcutId,
    pub(crate) slot: KeySlot,
}

/// What a key press during a recording does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum RecordOutcome {
    /// Stop recording without a change (Esc).
    Cancel,
    /// Stop recording and change the action's keys.
    Edit(KeyEdit),
    /// Keep recording (a bare modifier).
    Wait,
}

/// The outcome of pressing `keystroke` while `slot` records. `binding` is the keystroke as it
/// would be saved, `None` for a bare modifier. Esc cancels; Backspace or Delete remove a clicked
/// key; every other key, also Backspace or Delete for "+", becomes the slot's key.
pub(super) fn record_outcome(
    slot: KeySlot,
    keystroke: &Keystroke,
    binding: Option<String>,
) -> RecordOutcome {
    let modifiers = keystroke.modifiers;
    let no_mods = !modifiers.control && !modifiers.alt && !modifiers.shift && !modifiers.platform;
    let key = keystroke.key.to_ascii_lowercase();
    if no_mods && key == "escape" {
        return RecordOutcome::Cancel;
    }
    if no_mods
        && (key == "backspace" || key == "delete")
        && let KeySlot::Key(index) = slot
    {
        return RecordOutcome::Edit(KeyEdit::Remove(index));
    }
    match (binding, slot) {
        (None, _) => RecordOutcome::Wait,
        (Some(binding), KeySlot::Key(index)) => {
            RecordOutcome::Edit(KeyEdit::Replace(index, binding))
        }
        (Some(binding), KeySlot::New) => RecordOutcome::Edit(KeyEdit::Add(binding)),
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::Keystroke;

    use super::{KeySlot, RecordOutcome, record_outcome};
    use crate::actions::KeyEdit;

    fn press(
        key: &'static str,
        slot: KeySlot,
    ) -> Result<RecordOutcome, Box<dyn std::error::Error>> {
        let keystroke = Keystroke::parse(key)?;
        let binding = (!matches!(key, "shift" | "cmd")).then(|| key.to_owned());
        Ok(record_outcome(slot, &keystroke, binding))
    }

    #[test]
    fn a_key_replaces_the_clicked_badge_or_adds_one() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            press("cmd-e", KeySlot::Key(1))?,
            RecordOutcome::Edit(KeyEdit::Replace(1, String::from("cmd-e")))
        );
        assert_eq!(
            press("cmd-e", KeySlot::New)?,
            RecordOutcome::Edit(KeyEdit::Add(String::from("cmd-e")))
        );
        assert_eq!(press("shift", KeySlot::New)?, RecordOutcome::Wait);
        Ok(())
    }

    #[test]
    fn escape_cancels_and_backspace_removes_the_recorded_key()
    -> Result<(), Box<dyn std::error::Error>> {
        for slot in [KeySlot::Key(0), KeySlot::New] {
            assert_eq!(press("escape", slot)?, RecordOutcome::Cancel);
        }
        for key in ["backspace", "delete"] {
            assert_eq!(
                press(key, KeySlot::Key(2))?,
                RecordOutcome::Edit(KeyEdit::Remove(2))
            );
            // On "+" they are recorded, so a removed bare Delete can be added back.
            assert_eq!(
                press(key, KeySlot::New)?,
                RecordOutcome::Edit(KeyEdit::Add(key.to_owned()))
            );
        }
        // With a modifier they are keys like any other.
        assert_eq!(
            press("cmd-backspace", KeySlot::New)?,
            RecordOutcome::Edit(KeyEdit::Add(String::from("cmd-backspace")))
        );
        Ok(())
    }
}
