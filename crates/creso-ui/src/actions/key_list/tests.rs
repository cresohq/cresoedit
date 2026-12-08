use creso_core::KeyOverrides;

use super::{KeyEdit, edited_keys, effective_keys_in, override_for};
use crate::actions::style::KeyStyle;
use crate::actions::{SHORTCUT_SPECS, ShortcutSpec};

const STYLES: [KeyStyle; 3] = [KeyStyle::Mac, KeyStyle::LinuxCtrl, KeyStyle::LinuxSuper];

fn keys(list: &[&str]) -> Vec<String> {
    list.iter().map(|key| (*key).to_owned()).collect()
}

fn spec(id: &str) -> Result<&'static ShortcutSpec, String> {
    SHORTCUT_SPECS
        .iter()
        .find(|spec| spec.id == id)
        .ok_or_else(|| format!("{id} is missing from the catalog"))
}

#[test]
fn an_override_replaces_the_whole_default_list() -> Result<(), String> {
    let quick_open = spec("quick_open")?;
    let mut overrides = KeyOverrides::new();
    for style in STYLES {
        assert_eq!(
            effective_keys_in(quick_open, &overrides, style),
            keys(&["secondary-t", "secondary-p"])
        );
    }
    // A single string from an old config.
    overrides.insert(String::from("quick_open"), keys(&[" cmd-e "]));
    assert_eq!(
        effective_keys_in(quick_open, &overrides, KeyStyle::Mac),
        keys(&["cmd-e"])
    );
    // All keys removed: the action stays unbound.
    overrides.insert(String::from("quick_open"), Vec::new());
    assert_eq!(
        effective_keys_in(quick_open, &overrides, KeyStyle::Mac),
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn edits_add_remove_and_replace_single_keys() {
    let style = KeyStyle::Mac;
    let start = keys(&["secondary-t", "secondary-p"]);
    assert_eq!(
        edited_keys(&start, KeyEdit::Add(String::from("cmd-e")), style),
        keys(&["secondary-t", "secondary-p", "cmd-e"])
    );
    // A key the action already has (in another spelling) is not added twice.
    assert_eq!(
        edited_keys(&start, KeyEdit::Add(String::from("cmd-p")), style),
        start
    );
    assert_eq!(
        edited_keys(&start, KeyEdit::Remove(0), style),
        keys(&["secondary-p"])
    );
    assert_eq!(edited_keys(&start, KeyEdit::Remove(5), style), start);
    assert_eq!(
        edited_keys(&start, KeyEdit::Replace(1, String::from("cmd-e")), style),
        keys(&["secondary-t", "cmd-e"])
    );
    // Re-recording a key as one the action already has merges the two.
    assert_eq!(
        edited_keys(&start, KeyEdit::Replace(0, String::from("cmd-p")), style),
        keys(&["cmd-p"])
    );
    assert_eq!(
        edited_keys(&start, KeyEdit::Replace(2, String::from("cmd-e")), style),
        start
    );
}

#[test]
fn the_defaults_in_order_store_no_override() -> Result<(), String> {
    let quick_open = spec("quick_open")?;
    for style in STYLES {
        assert_eq!(
            override_for(quick_open, keys(&["cmd-t", "secondary-p"]), style),
            None
        );
        assert_eq!(
            override_for(quick_open, keys(&["secondary-p", "secondary-t"]), style),
            Some(keys(&["secondary-p", "secondary-t"]))
        );
        assert_eq!(
            override_for(quick_open, keys(&["secondary-t"]), style),
            Some(keys(&["secondary-t"]))
        );
        assert_eq!(
            override_for(quick_open, Vec::new(), style),
            Some(Vec::new())
        );
    }
    // An action without default keys is back at its defaults once its last key is removed.
    let minimap = spec("toggle_minimap")?;
    assert_eq!(override_for(minimap, Vec::new(), KeyStyle::Mac), None);
    // Under Linux Ctrl the defaults of Next Tab are other keys.
    let next_tab = spec("next_tab")?;
    let ctrl = keys(&["ctrl-tab", "ctrl-pagedown"]);
    assert_eq!(
        override_for(next_tab, ctrl.clone(), KeyStyle::LinuxCtrl),
        None
    );
    assert_eq!(
        override_for(next_tab, ctrl.clone(), KeyStyle::Mac),
        Some(ctrl)
    );
    Ok(())
}
