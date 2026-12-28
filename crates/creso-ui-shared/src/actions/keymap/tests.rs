use std::collections::BTreeMap;

use creso_kit::{KeyBinding, KeyContext, Keymap, Keystroke, NoAction};

use super::{
    binding_contexts, bindings_behind, customizable_bindings, is_emacs_shell_key, is_shell_key,
    keys_to_bind, overridden_default_keys, prebound_changes, shell_keys, styled_bindings,
};
use crate::actions::style::KeyStyle;
use crate::actions::{
    EDITOR_CONTEXT, FindInTerminal, NewTab, NextTab, PrevTab, QuickOpen, SHORTCUT_SPECS,
    TERMINAL_CONTEXT, ToggleTerminal,
};
use creso_kit::component::input::Search;

#[test]
fn startup_disables_only_overridden_defaults() {
    for style in [KeyStyle::Mac, KeyStyle::LinuxCtrl, KeyStyle::LinuxSuper] {
        assert_eq!(overridden_default_keys(&BTreeMap::new(), style), Vec::new());
    }

    let mut overrides = BTreeMap::new();
    overrides.insert(
        String::from("add_cursor_above"),
        vec![String::from("ctrl-shift-alt-up")],
    );
    overrides.insert(String::from("add_cursor_below"), Vec::new());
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
fn startup_disables_a_removed_second_key_but_not_the_kept_ones() {
    let mut overrides = BTreeMap::new();
    // Quick Open without ⌘P, Zoom In with its keys in another order and one more.
    overrides.insert(String::from("quick_open"), vec![String::from("cmd-t")]);
    overrides.insert(
        String::from("zoom_in"),
        vec![
            String::from("cmd-="),
            String::from("secondary-+"),
            String::from("cmd-shift-="),
            String::from("cmd-alt-="),
        ],
    );
    assert_eq!(
        overridden_default_keys(&overrides, KeyStyle::Mac),
        vec![(String::from("cmd-p"), None)]
    );
    assert_eq!(
        overridden_default_keys(&overrides, KeyStyle::LinuxCtrl),
        vec![(String::from("ctrl-p"), None)]
    );
    // Without Ctrl+P, Quick Open leaves that key to the shell.
    let keys = shell_keys(&overrides, KeyStyle::LinuxCtrl);
    assert!(!keys.iter().any(|key| key == "ctrl-p"));
    assert!(keys.iter().any(|key| key == "ctrl-t"));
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

    // Overrides are followed: a Quick Open list without Ctrl+T and Ctrl+P frees both keys.
    let mut overrides = BTreeMap::new();
    overrides.insert(String::from("quick_open"), vec![String::from("cmd-e")]);
    overrides.insert(
        String::from("save_file"),
        vec![String::from("ctrl-shift-s")],
    );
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

#[test]
fn a_change_of_style_keeps_what_the_components_bind_on_a_disabled_key()
-> Result<(), Box<dyn std::error::Error>> {
    // `NextTab` stands for the text input's own undo on Ctrl+Z, `NewTab` for the app's.
    let base = vec![
        KeyBinding::new("ctrl-z", NextTab, Some(EDITOR_CONTEXT)),
        KeyBinding::new("ctrl-y", PrevTab, Some(EDITOR_CONTEXT)),
    ];
    let previous_style = KeyBinding::new("ctrl-z", NewTab, Some(EDITOR_CONTEXT));
    let disabled = KeyBinding::new("ctrl-z", NoAction, Some(EDITOR_CONTEXT));
    let key = [Keystroke::parse("ctrl-z")?];
    let input = [KeyContext::parse(EDITOR_CONTEXT)?];

    let mut bindings = base.clone();
    bindings.extend([previous_style, disabled.clone()]);
    let (bound, _) = Keymap::new(bindings.clone()).bindings_for_input(&key, &input);
    assert!(bound.is_empty(), "NoAction silences the component as well");

    let restored = bindings_behind(base.iter(), &[&disabled]);
    assert_eq!(restored.len(), 1, "only the binding on the disabled key");
    bindings.extend(restored);
    let (bound, _) = Keymap::new(bindings).bindings_for_input(&key, &input);
    assert_eq!(bound.len(), 1);
    assert!(
        bound
            .first()
            .is_some_and(|binding| binding.action().partial_eq(&NextTab))
    );
    Ok(())
}

#[test]
fn prebound_movement_keys_are_not_bound_again() {
    let Some(line_start) = SHORTCUT_SPECS
        .iter()
        .find(|spec| spec.id == "move_line_start")
    else {
        return;
    };
    let mut overrides = BTreeMap::new();
    // The component's keys plus one of the user's: only the user's is bound by the shortcut.
    overrides.insert(
        String::from("move_line_start"),
        vec![
            String::from("secondary-left"),
            String::from("home"),
            String::from("ctrl-shift-a"),
        ],
    );
    assert_eq!(
        keys_to_bind(line_start, &overrides, KeyStyle::Mac),
        vec![String::from("ctrl-shift-a")]
    );
    // Other actions bind all their keys.
    let Some(save) = SHORTCUT_SPECS.iter().find(|spec| spec.id == "save_file") else {
        return;
    };
    overrides.insert(
        String::from("save_file"),
        vec![String::from("secondary-s"), String::from("ctrl-x ctrl-s")],
    );
    assert_eq!(
        keys_to_bind(save, &overrides, KeyStyle::Mac),
        vec![String::from("cmd-s"), String::from("ctrl-x ctrl-s")]
    );
}

#[test]
fn only_emacs_chords_and_meta_x_go_to_the_shell() {
    assert!(is_emacs_shell_key("ctrl-x ctrl-s"));
    assert!(is_emacs_shell_key("ctrl-x o"));
    assert!(is_emacs_shell_key("alt-x"));
    assert!(!is_emacs_shell_key("cmd-s"));
    assert!(!is_emacs_shell_key("alt-z"));
    assert!(!is_emacs_shell_key("ctrl-tab"));
}

/// The Emacs chords as the keymap binds them: the component's `Ctrl+X` cut, the preset's
/// disabled `Ctrl+X` in inputs (Linux), the global Save chord, then the terminal pass-through.
fn emacs_keymap() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("ctrl-x", creso_kit::base::input::Cut, Some(EDITOR_CONTEXT)),
        KeyBinding::new("ctrl-x", NoAction, Some(EDITOR_CONTEXT)),
        KeyBinding::new("ctrl-x ctrl-s", crate::actions::SaveFile, None),
        KeyBinding::new("ctrl-x ctrl-s", NoAction, Some(TERMINAL_CONTEXT)),
    ]
}

#[test]
fn an_emacs_chord_waits_in_an_input_and_saves() -> Result<(), Box<dyn std::error::Error>> {
    let keymap = Keymap::new(emacs_keymap());
    let editor = [
        KeyContext::parse("Workspace")?,
        KeyContext::parse(EDITOR_CONTEXT)?,
    ];
    let prefix = [Keystroke::parse("ctrl-x")?];
    let (bound, pending) = keymap.bindings_for_input(&prefix, &editor);
    assert!(bound.is_empty(), "Ctrl+X no longer cuts");
    assert!(pending, "Ctrl+X starts the chord");
    let chord = [Keystroke::parse("ctrl-x")?, Keystroke::parse("ctrl-s")?];
    let (bound, _) = keymap.bindings_for_input(&chord, &editor);
    assert!(
        bound
            .first()
            .is_some_and(|binding| binding.action().partial_eq(&crate::actions::SaveFile))
    );
    Ok(())
}

#[test]
fn an_emacs_chord_stays_with_the_shell_in_a_terminal() -> Result<(), Box<dyn std::error::Error>> {
    let keymap = Keymap::new(emacs_keymap());
    let terminal = [
        KeyContext::parse("Workspace")?,
        KeyContext::parse(TERMINAL_CONTEXT)?,
    ];
    let prefix = [Keystroke::parse("ctrl-x")?];
    let (bound, pending) = keymap.bindings_for_input(&prefix, &terminal);
    assert!(bound.is_empty());
    assert!(!pending, "Ctrl+X reaches the shell at once");
    let chord = [Keystroke::parse("ctrl-x")?, Keystroke::parse("ctrl-s")?];
    let (bound, _) = keymap.bindings_for_input(&chord, &terminal);
    assert!(bound.is_empty(), "the chord does not save in the terminal");
    Ok(())
}

#[test]
fn a_removed_component_key_is_switched_off_and_back_on() {
    let mut overrides = BTreeMap::new();
    overrides.insert(String::from("move_left"), vec![String::from("ctrl-b")]);
    let (off, on) = prebound_changes(&overrides, KeyStyle::Mac);
    assert!(
        off.contains(&String::from("left")),
        "Left no longer moves left"
    );
    assert!(!on.contains(&String::from("left")));
    // Reset: the component's key is in effect again.
    let (off, on) = prebound_changes(&BTreeMap::new(), KeyStyle::Mac);
    assert!(on.contains(&String::from("left")));
    assert!(off.is_empty(), "the defaults switch nothing off: {off:?}");
}

/// What `keys` runs in the contexts `stack` (outermost first) of `keymap`.
fn bound_in(
    keymap: &Keymap,
    keys: &'static str,
    stack: &[&str],
) -> Result<Vec<KeyBinding>, Box<dyn std::error::Error>> {
    let input = keys
        .split(' ')
        .map(Keystroke::parse)
        .collect::<Result<Vec<_>, _>>()?;
    let contexts = stack
        .iter()
        .map(|context| KeyContext::parse(context))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(keymap.bindings_for_input(&input, &contexts).0.into_vec())
}

#[test]
fn global_ctrl_letters_reach_the_shell_in_a_focused_terminal()
-> Result<(), Box<dyn std::error::Error>> {
    let cx = creso_kit::TestAppContext::single();
    let (bindings, _) =
        cx.update(|cx| customizable_bindings(&BTreeMap::new(), &[], KeyStyle::LinuxCtrl, cx));
    let keymap = Keymap::new(bindings);
    let terminal = ["Workspace", TERMINAL_CONTEXT];
    let editor = ["Workspace", EDITOR_CONTEXT];
    for key in ["ctrl-f", "ctrl-p", "ctrl-t"] {
        assert!(bound_in(&keymap, key, &terminal)?.is_empty(), "{key}");
    }
    let runs = |keys: &'static str, stack: &[&str], action: &dyn creso_kit::Action| {
        bound_in(&keymap, keys, stack).map(|bound| {
            bound
                .first()
                .is_some_and(|binding| binding.action().partial_eq(action))
        })
    };
    assert!(runs("ctrl-f", &editor, &Search)?);
    assert!(runs("ctrl-p", &editor, &QuickOpen)?);
    // The terminal's own shortcuts still work there.
    assert!(runs("ctrl-shift-f", &terminal, &FindInTerminal)?);
    assert!(runs("ctrl-j", &terminal, &ToggleTerminal)?);
    Ok(())
}

#[test]
fn a_ctrl_letter_bound_in_the_terminal_stays_there() -> Result<(), Box<dyn std::error::Error>> {
    let mut overrides = BTreeMap::new();
    overrides.insert(
        String::from("find_in_terminal"),
        vec![String::from("cmd-f")],
    );
    assert!(!shell_keys(&overrides, KeyStyle::LinuxCtrl).contains(&String::from("ctrl-f")));
    let cx = creso_kit::TestAppContext::single();
    let (bindings, _) =
        cx.update(|cx| customizable_bindings(&overrides, &[], KeyStyle::LinuxCtrl, cx));
    let keymap = Keymap::new(bindings);
    let bound = bound_in(&keymap, "ctrl-f", &["Workspace", TERMINAL_CONTEXT])?;
    assert!(
        bound
            .first()
            .is_some_and(|binding| binding.action().partial_eq(&FindInTerminal))
    );
    Ok(())
}

#[test]
fn a_style_key_removed_and_reset_moves_again_without_a_restart()
-> Result<(), Box<dyn std::error::Error>> {
    use creso_core::KeymapPreset;
    use creso_kit::base::input::MoveToPreviousWord;

    let style = KeyStyle::LinuxSuper;
    let input = ["Workspace", EDITOR_CONTEXT];
    let moves_by_word = |bindings: &[KeyBinding]| {
        bound_in(&Keymap::new(bindings.to_vec()), "alt-left", &input).map(|bound| {
            bound
                .last()
                .is_some_and(|binding| binding.action().partial_eq(&MoveToPreviousWord))
        })
    };
    let cx = creso_kit::TestAppContext::single();
    // As at a start: the style's bindings (Alt+Left among them), then the shortcuts.
    let mut keymap = cx.update(|cx| styled_bindings(style, KeymapPreset::Default, cx));
    let (bindings, bound) = cx.update(|cx| customizable_bindings(&BTreeMap::new(), &[], style, cx));
    keymap.extend(bindings);
    assert!(moves_by_word(&keymap)?, "Alt+Left moves by word at a start");

    let mut removed = BTreeMap::new();
    removed.insert(
        String::from("move_word_left"),
        vec![String::from("ctrl-left")],
    );
    let (bindings, bound) = cx.update(|cx| customizable_bindings(&removed, &bound, style, cx));
    keymap.extend(bindings);
    assert!(
        bound_in(&Keymap::new(keymap.clone()), "alt-left", &input)?.is_empty(),
        "a removed Alt+Left does nothing"
    );

    let (bindings, _) = cx.update(|cx| customizable_bindings(&BTreeMap::new(), &bound, style, cx));
    keymap.extend(bindings);
    assert!(
        moves_by_word(&keymap)?,
        "a reset Alt+Left moves by word again"
    );
    Ok(())
}
