use creso_core::KeyOverrides;

use super::{KeyConflict, ShortcutAssignment, effective_shortcut_conflicts, shortcut_conflicts};
use crate::actions::KeyStyle;

const EDITOR: &[Option<&str>] = &[Some("editor")];
const GLOBAL: &[Option<&str>] = &[None, Some("editor")];
const SIDEBAR: &[Option<&str>] = &[Some("sidebar")];
const STYLES: [KeyStyle; 3] = [KeyStyle::Mac, KeyStyle::LinuxCtrl, KeyStyle::LinuxSuper];

fn assignment(
    id: &'static str,
    contexts: &'static [Option<&'static str>],
    keys: &[&str],
) -> ShortcutAssignment {
    ShortcutAssignment {
        id,
        label: id,
        contexts,
        written: keys.join(" "),
        keys: keys.iter().map(|key| (*key).to_owned()).collect(),
    }
}

fn conflict(key: &str, with: &'static str) -> KeyConflict {
    KeyConflict {
        key: key.to_owned(),
        with: with.into(),
    }
}

fn withs(conflicts: Option<&Vec<KeyConflict>>) -> Vec<String> {
    conflicts.map_or_else(Vec::new, |list| {
        list.iter()
            .map(|conflict| conflict.with.to_string())
            .collect()
    })
}

fn set(overrides: &mut KeyOverrides, id: &str, keys: &[&str]) {
    overrides.insert(
        id.to_owned(),
        keys.iter().map(|key| (*key).to_owned()).collect(),
    );
}

#[test]
fn detects_collisions_with_global_and_shared_contexts() {
    let conflicts = shortcut_conflicts(&[
        assignment("global", GLOBAL, &["cmd-k"]),
        assignment("format", EDITOR, &["cmd-k"]),
        assignment("find", EDITOR, &["cmd-k"]),
        assignment("reveal", SIDEBAR, &["cmd-k"]),
    ]);

    assert_eq!(withs(conflicts.get("global")), ["format", "find", "reveal"]);
    assert_eq!(withs(conflicts.get("format")), ["global", "find"]);
    assert_eq!(withs(conflicts.get("find")), ["global", "format"]);
    assert_eq!(withs(conflicts.get("reveal")), ["global"]);
}

#[test]
fn ignores_unbound_actions_distinct_key_sequences_and_keys_of_one_action() {
    assert!(
        shortcut_conflicts(&[
            assignment("format", EDITOR, &[]),
            assignment("find", GLOBAL, &[]),
            assignment("replace", EDITOR, &["cmd-k", "cmd-r"]),
            assignment("open", GLOBAL, &["cmd-k"]),
            assignment("open", GLOBAL, &["cmd-k"]),
        ])
        .is_empty()
    );
}

#[test]
fn configured_overrides_are_compared_to_active_defaults_after_parsing() {
    for style in STYLES {
        let mut overrides = KeyOverrides::new();
        let defaults = effective_shortcut_conflicts(&overrides, style);
        assert!(
            defaults.is_empty(),
            "default shortcuts conflict under {style:?}: {defaults:?}"
        );

        // Saved on a Mac as `cmd-…`: it follows the style like the defaults do.
        set(&mut overrides, "format_document", &["  shift-cmd-s  "]);
        let conflicts = effective_shortcut_conflicts(&overrides, style);
        assert_eq!(
            conflicts.get("format_document"),
            Some(&vec![conflict("shift-cmd-s", "Save File As")])
        );
        assert_eq!(
            conflicts.get("save_file_as"),
            Some(&vec![conflict("secondary-shift-s", "Format Document")])
        );

        set(&mut overrides, "save_file_as", &[]);
        assert!(effective_shortcut_conflicts(&overrides, style).is_empty());
    }
}

#[test]
fn every_key_of_an_action_is_checked() {
    for style in STYLES {
        let mut overrides = KeyOverrides::new();
        // ⌘P is Quick Open's second default key.
        set(&mut overrides, "format_document", &["alt-shift-f", "cmd-p"]);
        let conflicts = effective_shortcut_conflicts(&overrides, style);
        assert_eq!(
            conflicts.get("format_document"),
            Some(&vec![conflict("cmd-p", "Quick Open / Switch Tab")])
        );
        assert_eq!(
            conflicts.get("quick_open"),
            Some(&vec![conflict("secondary-p", "Format Document")])
        );
    }
}

#[test]
fn an_explicit_ctrl_key_only_conflicts_where_ctrl_is_the_main_modifier() {
    let mut overrides = KeyOverrides::new();
    set(&mut overrides, "format_document", &["ctrl-s"]);
    assert!(effective_shortcut_conflicts(&overrides, KeyStyle::Mac).is_empty());
    assert!(effective_shortcut_conflicts(&overrides, KeyStyle::LinuxSuper).is_empty());
    let conflicts = effective_shortcut_conflicts(&overrides, KeyStyle::LinuxCtrl);
    assert_eq!(
        conflicts.get("format_document"),
        Some(&vec![conflict("ctrl-s", "Save File")])
    );
}

#[test]
fn find_in_terminal_only_shares_its_key_with_the_finds_it_replaces() {
    for style in STYLES {
        let mut overrides = KeyOverrides::new();
        // Same key as Find in File: Find in Terminal takes it over in the terminal.
        set(&mut overrides, "find_in_terminal", &["secondary-f"]);
        assert!(effective_shortcut_conflicts(&overrides, style).is_empty());
        // Any other shortcut's key is a conflict.
        set(&mut overrides, "find_in_terminal", &["secondary-t"]);
        assert_eq!(
            withs(effective_shortcut_conflicts(&overrides, style).get("find_in_terminal")),
            ["Quick Open / Switch Tab"]
        );
    }
}
