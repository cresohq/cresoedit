//! Which key presses stay with the Settings search field instead of becoming a shortcut search.

use crate::actions::KeyStyle;

/// Whether a captured binding (see [`crate::actions::keystroke_to_binding_string`]) is one of
/// the usual clipboard, undo, and caret commands of a text field. Those keep working in the
/// search field; every other shortcut pressed there searches for itself.
pub(super) fn is_text_field_command(binding: &str, style: KeyStyle) -> bool {
    matches!(
        binding,
        "cmd-a"
            | "cmd-c"
            | "cmd-v"
            | "cmd-x"
            | "cmd-z"
            | "cmd-shift-z"
            | "cmd-left"
            | "cmd-right"
            | "cmd-shift-left"
            | "cmd-shift-right"
            | "ctrl-a"
            | "ctrl-c"
            | "ctrl-v"
            | "ctrl-x"
            | "ctrl-z"
            | "ctrl-y"
            | "alt-left"
            | "alt-right"
            | "alt-shift-left"
            | "alt-shift-right"
    ) || (style != KeyStyle::Mac
        && matches!(
            binding,
            // Word movement, word deletion, and redo of Linux text fields.
            "ctrl-left"
                | "ctrl-right"
                | "ctrl-shift-left"
                | "ctrl-shift-right"
                | "ctrl-backspace"
                | "ctrl-delete"
                | "ctrl-shift-z"
        ))
}

#[cfg(test)]
mod tests {
    use super::is_text_field_command;
    use crate::actions::KeyStyle;

    const STYLES: [KeyStyle; 3] = [KeyStyle::Mac, KeyStyle::LinuxCtrl, KeyStyle::LinuxSuper];

    #[test]
    fn clipboard_undo_and_caret_keys_stay_with_the_field() {
        for style in STYLES {
            for binding in [
                "cmd-a",
                "cmd-v",
                "cmd-shift-z",
                "ctrl-c",
                "ctrl-y",
                "alt-left",
            ] {
                assert!(is_text_field_command(binding, style), "{binding}");
            }
            for binding in ["cmd-s", "cmd-shift-p", "ctrl-tab", "alt-z", "f12", ""] {
                assert!(!is_text_field_command(binding, style), "{binding}");
            }
        }
    }

    #[test]
    fn linux_text_fields_also_keep_their_word_keys() {
        for binding in [
            "ctrl-left",
            "ctrl-shift-right",
            "ctrl-backspace",
            "ctrl-shift-z",
        ] {
            assert!(!is_text_field_command(binding, KeyStyle::Mac), "{binding}");
            assert!(
                is_text_field_command(binding, KeyStyle::LinuxCtrl),
                "{binding}"
            );
            assert!(
                is_text_field_command(binding, KeyStyle::LinuxSuper),
                "{binding}"
            );
        }
    }
}
