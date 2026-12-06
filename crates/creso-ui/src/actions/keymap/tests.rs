use std::collections::BTreeMap;

use super::{binding_contexts, is_shell_key, overridden_default_keys, shell_keys};
use crate::actions::style::KeyStyle;
use crate::actions::{EDITOR_CONTEXT, SHORTCUT_SPECS, TERMINAL_CONTEXT};

#[test]
fn startup_disables_only_overridden_defaults() {
    for style in [KeyStyle::Mac, KeyStyle::LinuxCtrl, KeyStyle::LinuxSuper] {
        assert_eq!(overridden_default_keys(&BTreeMap::new(), style), Vec::new());
    }

    let mut overrides = BTreeMap::new();
    overrides.insert(
        String::from("add_cursor_above"),
        String::from("ctrl-shift-alt-up"),
    );
    overrides.insert(String::from("add_cursor_below"), String::new());
    assert_eq!(
        overridden_default_keys(&overrides, KeyStyle::Mac),
        vec![
            (String::from("cmd-alt-up"), Some(EDITOR_CONTEXT)),
            (String::from("cmd-alt-down"), Some(EDITOR_CONTEXT)),
        ]
    );
    assert_eq!(
        overridden_default_keys(&overrides, KeyStyle::LinuxSuper),
        vec![
            (String::from("super-alt-up"), Some(EDITOR_CONTEXT)),
            (String::from("super-alt-down"), Some(EDITOR_CONTEXT)),
        ]
    );
    // The Linux defaults of these two are different keys, not just another modifier.
    assert_eq!(
        overridden_default_keys(&overrides, KeyStyle::LinuxCtrl),
        vec![
            (String::from("ctrl-shift-up"), Some(EDITOR_CONTEXT)),
            (String::from("ctrl-shift-down"), Some(EDITOR_CONTEXT)),
        ]
    );
}

#[test]
fn only_plain_ctrl_letters_of_the_ctrl_style_belong_to_the_shell() {
    for key in ["ctrl-w", "ctrl-p", "ctrl-l", "ctrl-\\", "ctrl-k ctrl-0"] {
        assert!(is_shell_key(key, KeyStyle::LinuxCtrl), "{key}");
        assert!(!is_shell_key(key, KeyStyle::LinuxSuper), "{key}");
        assert!(!is_shell_key(key, KeyStyle::Mac), "{key}");
    }
    for key in [
        "ctrl-shift-p",
        "ctrl-alt-w",
        "ctrl-tab",
        "ctrl-,",
        "ctrl-0",
        "ctrl--",
        "ctrl-f2",
        "alt-z",
        "super-w",
        "f11",
        "",
    ] {
        assert!(!is_shell_key(key, KeyStyle::LinuxCtrl), "{key}");
    }
}

#[test]
fn the_terminal_keeps_shell_keys_but_not_its_own_toggle() {
    let none = BTreeMap::new();
    let keys = shell_keys(&none, KeyStyle::LinuxCtrl);
    for key in [
        "ctrl-w", "ctrl-t", "ctrl-p", "ctrl-s", "ctrl-b", "ctrl-l", "ctrl-\\",
    ] {
        assert!(keys.iter().any(|shell| shell == key), "{key}");
    }
    // Toggle Terminal must work from inside the terminal; editor-only keys are not global.
    for key in ["ctrl-j", "ctrl-d", "ctrl-shift-p"] {
        assert!(!keys.iter().any(|shell| shell == key), "{key}");
    }
    assert_eq!(
        shell_keys(&none, KeyStyle::LinuxSuper),
        Vec::<String>::new()
    );
    assert_eq!(shell_keys(&none, KeyStyle::Mac), Vec::<String>::new());

    // Overrides are followed, and a customized Quick Open drops its second key.
    let mut overrides = BTreeMap::new();
    overrides.insert(String::from("quick_open"), String::from("cmd-e"));
    overrides.insert(String::from("save_file"), String::from("ctrl-shift-s"));
    let keys = shell_keys(&overrides, KeyStyle::LinuxCtrl);
    assert!(keys.iter().any(|key| key == "ctrl-e"));
    for key in ["ctrl-t", "ctrl-p", "ctrl-s"] {
        assert!(!keys.iter().any(|shell| shell == key), "{key}");
    }
}

#[test]
fn toggle_terminal_is_also_bound_inside_the_terminal_under_ctrl() -> Result<(), &'static str> {
    let toggle = SHORTCUT_SPECS
        .iter()
        .find(|spec| spec.id == "toggle_terminal")
        .ok_or("toggle_terminal is missing from the catalog")?;
    assert_eq!(
        binding_contexts(toggle, KeyStyle::LinuxCtrl),
        vec![None, Some(TERMINAL_CONTEXT)]
    );
    for style in [KeyStyle::Mac, KeyStyle::LinuxSuper] {
        assert_eq!(binding_contexts(toggle, style), toggle.contexts.to_vec());
    }
    for other in SHORTCUT_SPECS
        .iter()
        .filter(|spec| spec.id != "toggle_terminal")
    {
        assert_eq!(
            binding_contexts(other, KeyStyle::LinuxCtrl),
            other.contexts.to_vec(),
            "{}",
            other.id
        );
    }
    Ok(())
}
