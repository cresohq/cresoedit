//! What a key press in a custom editor tab does, without GPUI: a cursor move the host handles,
//! input for the extension, or nothing (the key goes on to the workspace shortcuts).

use creso_extensions::editors::{Input, Modifiers};

use super::model::Move;

/// Keys sent by name (they type no text).
const NAMED: &[&str] = &[
    "enter",
    "tab",
    "backspace",
    "delete",
    "escape",
    "insert",
    "space",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f9",
    "f10",
    "f11",
    "f12",
];

/// Keys that change the document; read-only documents do not get them.
const EDITING: &[&str] = &["enter", "tab", "backspace", "delete", "insert", "space"];

/// What a key press does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum KeyAction {
    /// The host moves the cursor.
    Move { movement: Move, extend: bool },
    /// The host drops the selection (Escape with host navigation).
    Collapse,
    /// Read the clipboard and send it as [`Input::Paste`].
    Paste,
    /// Send this input.
    Send(Input),
}

/// One key press.
#[derive(Debug, Clone, Copy)]
pub(super) struct Press<'a> {
    pub(super) key: &'a str,
    pub(super) key_char: Option<&'a str>,
    pub(super) modifiers: Modifiers,
    /// Command on macOS, Control elsewhere.
    pub(super) secondary: bool,
}

/// The action of `press`, or `None` to let the key reach the workspace.
pub(super) fn action(press: Press<'_>, own_navigation: bool, read_only: bool) -> Option<KeyAction> {
    let Press {
        key,
        key_char,
        modifiers,
        secondary,
    } = press;
    if secondary {
        return shortcut(key, modifiers.shift, read_only);
    }
    if !own_navigation {
        if let Some(movement) = Move::from_key(key, modifiers.control || modifiers.platform) {
            return Some(KeyAction::Move {
                movement,
                extend: modifiers.shift,
            });
        }
        if key == "escape" {
            return Some(KeyAction::Collapse);
        }
    }
    // A plain space types text; named keys with modifiers are keys.
    let typed = key_char.filter(|text| {
        !text.is_empty()
            && !text.chars().any(char::is_control)
            && !modifiers.control
            && !modifiers.platform
    });
    if let Some(text) = typed
        && !(NAMED.contains(&key) && key != "space")
    {
        return (!read_only).then(|| {
            KeyAction::Send(Input::Text {
                text: text.to_owned(),
            })
        });
    }
    let known = NAMED.contains(&key) || Move::from_key(key, false).is_some();
    if !known || modifiers.control || modifiers.platform {
        return None;
    }
    if read_only && EDITING.contains(&key) {
        return None;
    }
    Some(KeyAction::Send(Input::Key {
        key: key.to_owned(),
        modifiers,
    }))
}

/// Clipboard and undo shortcuts; every other secondary shortcut belongs to the workspace.
fn shortcut(key: &str, shift: bool, read_only: bool) -> Option<KeyAction> {
    let action = match (key, shift) {
        ("c", false) => return Some(KeyAction::Send(Input::Copy)),
        ("x", false) => KeyAction::Send(Input::Cut),
        ("v", false) => KeyAction::Paste,
        ("z", false) => KeyAction::Send(Input::Undo),
        ("z", true) | ("y", false) => KeyAction::Send(Input::Redo),
        _ => return None,
    };
    (!read_only).then_some(action)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press<'a>(key: &'a str, key_char: Option<&'a str>) -> Press<'a> {
        Press {
            key,
            key_char,
            modifiers: Modifiers::default(),
            secondary: false,
        }
    }

    #[test]
    fn host_navigation_moves_locally_and_extension_navigation_sends_keys() {
        let mut down = press("down", None);
        down.modifiers.shift = true;
        assert_eq!(
            action(down, false, false),
            Some(KeyAction::Move {
                movement: Move::Down,
                extend: true
            })
        );
        assert!(matches!(
            action(down, true, false),
            Some(KeyAction::Send(Input::Key { ref key, modifiers })) if key == "down" && modifiers.shift
        ));
        assert_eq!(
            action(press("escape", None), false, false),
            Some(KeyAction::Collapse)
        );
    }

    #[test]
    fn text_and_named_keys() {
        assert_eq!(
            action(press("a", Some("a")), false, false),
            Some(KeyAction::Send(Input::Text { text: "a".into() }))
        );
        assert_eq!(
            action(press("space", Some(" ")), false, false),
            Some(KeyAction::Send(Input::Text { text: " ".into() }))
        );
        assert!(matches!(
            action(press("enter", Some("\n")), false, false),
            Some(KeyAction::Send(Input::Key { ref key, .. })) if key == "enter"
        ));
        assert_eq!(action(press("a", Some("a")), false, true), None);
        assert_eq!(action(press("delete", None), false, true), None);
        assert_eq!(action(press("menu", None), false, false), None);
    }

    #[test]
    fn only_clipboard_and_undo_shortcuts_are_taken() {
        let mut copy = press("c", Some("c"));
        copy.secondary = true;
        assert_eq!(
            action(copy, false, true),
            Some(KeyAction::Send(Input::Copy))
        );
        let mut paste = press("v", Some("v"));
        paste.secondary = true;
        assert_eq!(action(paste, false, false), Some(KeyAction::Paste));
        assert_eq!(action(paste, false, true), None);
        let mut redo = press("z", Some("z"));
        redo.secondary = true;
        redo.modifiers.shift = true;
        assert_eq!(
            action(redo, false, false),
            Some(KeyAction::Send(Input::Redo))
        );
        let mut save = press("s", Some("s"));
        save.secondary = true;
        assert_eq!(action(save, false, false), None);
    }
}
