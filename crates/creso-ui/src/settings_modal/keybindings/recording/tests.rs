use gpui_kit::{Keystroke, Modifiers};

use super::{
    KeySlot, RecordOutcome, RecordingIntercept, ShortcutId, ShortcutRecording, intercept_recording,
    record_outcome,
};
use crate::actions::{KeyEdit, keystroke_to_binding_string};

fn press(key: &'static str, slot: KeySlot) -> Result<RecordOutcome, Box<dyn std::error::Error>> {
    let keystroke = Keystroke::parse(key)?;
    let binding = (!matches!(key, "shift" | "cmd")).then(|| key.to_owned());
    Ok(record_outcome(slot, &keystroke, binding))
}

fn recording_for(action_id: ShortcutId, slot: KeySlot) -> ShortcutRecording {
    ShortcutRecording { action_id, slot }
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
fn escape_cancels_and_backspace_removes_the_recorded_key() -> Result<(), Box<dyn std::error::Error>>
{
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

#[test]
fn inactive_recording_or_other_window_passes_through() -> Result<(), Box<dyn std::error::Error>> {
    let active = recording_for(ShortcutId::BuiltIn("save_file"), KeySlot::Key(0));
    for key in ["ctrl-shift-p", "ctrl-t", "ctrl-,", "escape"] {
        let keystroke = Keystroke::parse(key)?;
        let mut called = false;
        assert_eq!(
            intercept_recording(None, true, &keystroke, |_| {
                called = true;
                Some(key.to_owned())
            }),
            RecordingIntercept::PassThrough,
            "inactive recording should pass through {key}"
        );
        assert!(!called, "inactive recording must not convert {key}");

        assert_eq!(
            intercept_recording(Some(&active), false, &keystroke, |_| {
                called = true;
                Some(key.to_owned())
            }),
            RecordingIntercept::PassThrough,
            "recording in another window should pass through {key}"
        );
        assert!(!called, "other-window keystroke must not convert {key}");
    }
    Ok(())
}

#[test]
fn bound_shortcuts_are_captured_for_built_in_and_extension_rows()
-> Result<(), Box<dyn std::error::Error>> {
    let targets = [
        ShortcutId::BuiltIn("save_file"),
        ShortcutId::Extension(String::from("extension:text-tools/count_selected")),
    ];
    for action_id in targets {
        let replace = recording_for(action_id.clone(), KeySlot::Key(0));
        let add = recording_for(action_id, KeySlot::New);

        for key in [
            "ctrl-shift-p",
            "ctrl-t",
            "ctrl-,",
            "ctrl-s",
            "ctrl-c",
            "ctrl-x",
            "ctrl-alt-shift-y",
            "tab",
            "f1",
        ] {
            let keystroke = Keystroke::parse(key)?;
            assert_eq!(
                intercept_recording(
                    Some(&replace),
                    true,
                    &keystroke,
                    keystroke_to_binding_string
                ),
                RecordingIntercept::Capture(RecordOutcome::Edit(KeyEdit::Replace(
                    0,
                    key.to_owned(),
                ))),
                "replace {key}"
            );
            assert_eq!(
                intercept_recording(Some(&add), true, &keystroke, keystroke_to_binding_string),
                RecordingIntercept::Capture(RecordOutcome::Edit(KeyEdit::Add(key.to_owned()))),
                "add {key}"
            );
        }

        // Platform-modifier bindings resolve to `cmd-…` on macOS and `super-…` under LinuxCtrl.
        for key in ["cmd-shift-p", "cmd-t", "cmd-,"] {
            let keystroke = Keystroke::parse(key)?;
            let expected = keystroke_to_binding_string(&keystroke)
                .ok_or_else(|| format!("expected binding for {key}"))?;
            assert_eq!(
                intercept_recording(
                    Some(&replace),
                    true,
                    &keystroke,
                    keystroke_to_binding_string
                ),
                RecordingIntercept::Capture(RecordOutcome::Edit(KeyEdit::Replace(
                    0,
                    expected.clone(),
                ))),
                "replace {key}"
            );
            assert_eq!(
                intercept_recording(Some(&add), true, &keystroke, keystroke_to_binding_string),
                RecordingIntercept::Capture(RecordOutcome::Edit(KeyEdit::Add(expected))),
                "add {key}"
            );
        }
    }
    Ok(())
}

#[test]
fn escape_cancels_and_backspace_or_delete_edits_during_interception()
-> Result<(), Box<dyn std::error::Error>> {
    let replace = recording_for(
        ShortcutId::Extension(String::from("extension:text-tools/count_selected")),
        KeySlot::Key(1),
    );
    let add = recording_for(ShortcutId::BuiltIn("quick_open"), KeySlot::New);

    let escape = Keystroke::parse("escape")?;
    for active in [&replace, &add] {
        assert_eq!(
            intercept_recording(Some(active), true, &escape, keystroke_to_binding_string),
            RecordingIntercept::Capture(RecordOutcome::Cancel)
        );
    }

    for modified_escape in ["shift-escape", "ctrl-escape"] {
        let keystroke = Keystroke::parse(modified_escape)?;
        assert_eq!(
            intercept_recording(Some(&add), true, &keystroke, keystroke_to_binding_string),
            RecordingIntercept::Capture(RecordOutcome::Edit(KeyEdit::Add(
                modified_escape.to_owned(),
            )))
        );
    }

    for key in ["backspace", "delete"] {
        let keystroke = Keystroke::parse(key)?;
        assert_eq!(
            intercept_recording(
                Some(&replace),
                true,
                &keystroke,
                keystroke_to_binding_string
            ),
            RecordingIntercept::Capture(RecordOutcome::Edit(KeyEdit::Remove(1)))
        );
        assert_eq!(
            intercept_recording(Some(&add), true, &keystroke, keystroke_to_binding_string),
            RecordingIntercept::Capture(RecordOutcome::Edit(KeyEdit::Add(key.to_owned())))
        );
    }

    let ctrl_backspace = Keystroke::parse("ctrl-backspace")?;
    assert_eq!(
        intercept_recording(
            Some(&replace),
            true,
            &ctrl_backspace,
            keystroke_to_binding_string,
        ),
        RecordingIntercept::Capture(RecordOutcome::Edit(KeyEdit::Replace(
            1,
            String::from("ctrl-backspace"),
        )))
    );
    Ok(())
}

#[test]
fn bare_modifiers_are_captured_as_wait() {
    let active = recording_for(ShortcutId::BuiltIn("save_file"), KeySlot::Key(0));
    for key in ["shift", "control", "alt", "platform", "function"] {
        let keystroke = Keystroke {
            modifiers: Modifiers::none(),
            key: key.to_owned(),
            key_char: None,
        };
        let mut called = false;
        assert_eq!(
            intercept_recording(Some(&active), true, &keystroke, |_| {
                called = true;
                Some(key.to_owned())
            }),
            RecordingIntercept::Capture(RecordOutcome::Wait),
            "bare modifier {key}"
        );
        assert!(!called, "GPUI modifier key {key} waits before conversion");
    }

    for key in ["cmd", "super", "capslock"] {
        let keystroke = Keystroke {
            modifiers: Modifiers::none(),
            key: key.to_owned(),
            key_char: None,
        };
        assert_eq!(
            intercept_recording(Some(&active), true, &keystroke, keystroke_to_binding_string),
            RecordingIntercept::Capture(RecordOutcome::Wait),
            "bare modifier {key}"
        );
    }
}
