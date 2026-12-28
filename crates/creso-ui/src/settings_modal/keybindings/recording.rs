//! Recording a key in Settings → Shortcuts: which badge records, and what a key press does.

use creso_kit::Keystroke;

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

/// What the Settings keystroke interceptor should do with a key press when a badge may be
/// recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum RecordingIntercept {
    /// Recording is inactive or the keystroke belongs to another window; let normal keybinding
    /// dispatch run.
    PassThrough,
    /// Recording owns this keystroke; stop propagation before action bindings run and apply the
    /// outcome.
    Capture(RecordOutcome),
}

/// Decides whether `keystroke` should be intercepted for shortcut recording before global action
/// bindings run.
///
/// Captures every key press — including combinations already bound to built-in actions or
/// extension commands, `Esc`, `Backspace`, `Delete`, and bare modifiers — while a badge in this
/// window is recording. Returns [`RecordingIntercept::PassThrough`] without calling `binding`
/// when nothing is recording or when the keystroke came from another window.
pub(super) fn intercept_recording(
    recording: Option<&ShortcutRecording>,
    settings_in_window: bool,
    keystroke: &Keystroke,
    binding: impl FnOnce(&Keystroke) -> Option<String>,
) -> RecordingIntercept {
    let Some(recording) = recording.filter(|_| settings_in_window) else {
        return RecordingIntercept::PassThrough;
    };
    if keystroke.is_modifier_key() {
        return RecordingIntercept::Capture(RecordOutcome::Wait);
    }
    RecordingIntercept::Capture(record_outcome(
        recording.slot,
        keystroke,
        binding(keystroke),
    ))
}

/// The outcome of pressing `keystroke` while `slot` records. `binding` is the keystroke as it
/// would be saved, `None` for a bare modifier. `Esc` cancels; `Backspace` or `Delete` remove a
/// clicked key; every other key, also `Backspace` or `Delete` for `"+"`, becomes the slot's key.
fn record_outcome(slot: KeySlot, keystroke: &Keystroke, binding: Option<String>) -> RecordOutcome {
    if keystroke.is_modifier_key() {
        return RecordOutcome::Wait;
    }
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
mod tests;
