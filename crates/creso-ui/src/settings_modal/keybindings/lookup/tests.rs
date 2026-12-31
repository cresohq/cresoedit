use creso_kit::{KeyBinding, Keymap, Keystroke, NoAction, base::input::Copy};

use super::{ShortcutLookup, action_label, fixed_actions};
use crate::actions::{KeyStyle, QuickOpen, keystroke_to_binding_string};

#[test]
fn records_plain_keys_and_clipboard_commands_only_when_requested()
-> Result<(), Box<dyn std::error::Error>> {
    for key in [
        "p",
        "ctrl-c",
        "cmd-v",
        "ctrl-z",
        "backspace",
        "delete",
        "shift-escape",
    ] {
        let stroke = Keystroke::parse(key)?;
        let expected = keystroke_to_binding_string(&stroke).ok_or("missing binding")?;
        let mut lookup = ShortcutLookup::Idle;
        assert!(!lookup.capture(&stroke, Vec::new));
        lookup = ShortcutLookup::Listening;
        assert!(lookup.capture(&stroke, Vec::new));
        assert!(lookup.matches(&[expected], KeyStyle::current()));
        assert!(!lookup.capture(&stroke, Vec::new));
        assert!(lookup.capture(&Keystroke::parse("escape")?, Vec::new));
        assert!(!lookup.active());
    }
    Ok(())
}

#[test]
fn modifiers_wait_and_escape_cancels() -> Result<(), Box<dyn std::error::Error>> {
    let mut lookup = ShortcutLookup::Listening;
    assert!(lookup.capture(&Keystroke::parse("shift")?, Vec::new));
    assert!(matches!(lookup, ShortcutLookup::Listening));
    assert!(lookup.capture(&Keystroke::parse("escape")?, Vec::new));
    assert!(!lookup.active());
    Ok(())
}

#[test]
fn lookup_checks_the_first_stroke_of_every_binding_without_substring_matches() {
    let lookup = |key: &str| ShortcutLookup::Found {
        binding: key.to_owned(),
        fixed: Vec::new(),
    };
    let keys = [String::from("ctrl-k ctrl-x"), String::from("secondary-p")];
    assert!(lookup("ctrl-k").matches(&keys, KeyStyle::LinuxCtrl));
    assert!(lookup("ctrl-p").matches(&keys, KeyStyle::LinuxCtrl));
    assert!(lookup("cmd-p").matches(&keys, KeyStyle::Mac));
    assert!(!lookup("super-p").matches(&keys, KeyStyle::LinuxCtrl));
    assert!(lookup("super-p").matches(&[String::from("super-p")], KeyStyle::LinuxCtrl));
    for key in ["p", "ctrl-x", "ctrl-shift-p", "ctrl-pagedown"] {
        assert!(!lookup(key).matches(&keys, KeyStyle::LinuxCtrl));
    }
    assert!(!lookup("p").matches(&[], KeyStyle::Mac));
}

#[test]
fn includes_live_read_only_commands_once_and_skips_editable_or_disabled_ones()
-> Result<(), Box<dyn std::error::Error>> {
    let mut map = Keymap::new(vec![
        KeyBinding::new("ctrl-c", Copy, Some("Input")),
        KeyBinding::new("ctrl-c", Copy, Some("TextView")),
        KeyBinding::new("ctrl-c", QuickOpen, None),
    ]);
    let stroke = Keystroke::parse("ctrl-c")?;
    assert_eq!(fixed_actions(&map, &stroke), vec![action_label("Copy")]);
    map.add_bindings([KeyBinding::new("ctrl-c", NoAction, None)]);
    assert_eq!(fixed_actions(&map, &stroke).len(), 0);
    assert_eq!(action_label("input::SelectAll").as_ref(), "Select All");
    Ok(())
}
