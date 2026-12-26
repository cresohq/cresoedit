use creso_core::KeyOverrides;

use super::{is_text_field_command, shortcut_matches};
use crate::actions::{KeyStyle, SHORTCUT_SPECS, effective_keys_in, resolve_binding};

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

#[test]
fn a_pressed_key_finds_the_action_by_any_of_its_keys() {
    let overrides = KeyOverrides::new();
    for style in STYLES {
        let query = resolve_binding("cmd-p", style);
        let found: Vec<&str> = SHORTCUT_SPECS
            .iter()
            .filter(|spec| {
                let keys = effective_keys_in(spec, &overrides, style);
                shortcut_matches(spec, spec.category.text(), &keys, style, &query)
            })
            .map(|spec| spec.id)
            .collect();
        assert_eq!(found, ["quick_open"], "{style:?}");
    }
}

#[test]
fn typed_text_still_finds_keys_by_part() -> Result<(), String> {
    let style = KeyStyle::LinuxCtrl;
    let next_tab = SHORTCUT_SPECS
        .iter()
        .find(|spec| spec.id == "next_tab")
        .ok_or("next_tab is missing")?;
    let keys = effective_keys_in(next_tab, &KeyOverrides::new(), style);
    for query in [
        "pagedown",
        "pgdn",
        "ctrl",
        "ctrl-pagedown",
        "ctrl-tab",
        "next",
    ] {
        assert!(
            shortcut_matches(next_tab, "Files & Tabs", &keys, style, query),
            "{query}"
        );
    }
    let prev_tab = SHORTCUT_SPECS
        .iter()
        .find(|spec| spec.id == "prev_tab")
        .ok_or("prev_tab is missing")?;
    let prev_keys = effective_keys_in(prev_tab, &KeyOverrides::new(), style);
    for query in ["ctrl-shift", "ctrl-shift-tab", "shift"] {
        assert!(
            shortcut_matches(prev_tab, "Files & Tabs", &prev_keys, style, query),
            "{query}"
        );
    }
    for query in ["ctrl-p", "ctrl-shift-tab", "ctrl-page", "trl-tab"] {
        assert!(
            !shortcut_matches(next_tab, "Files & Tabs", &keys, style, query),
            "{query}"
        );
    }
    Ok(())
}
