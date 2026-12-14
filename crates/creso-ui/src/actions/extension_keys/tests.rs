use creso_core::KeyOverrides;

use super::{ExtensionConflict, ExtensionShortcut, TakenKey, keystrokes, resolve};
use crate::actions::KeyStyle;

fn shortcut(extension: &str, command: &str, key: Option<&str>) -> ExtensionShortcut {
    let addon = format!("example.{}", extension.to_lowercase());
    ExtensionShortcut {
        id: ExtensionShortcut::id_for(&addon, command),
        addon,
        command: command.into(),
        extension: extension.into(),
        label: command.into(),
        default_key: key.map(str::to_owned),
    }
}

fn taken(key: &str, by: &str) -> TakenKey {
    TakenKey {
        keys: keystrokes(key).unwrap_or_default(),
        by: by.into(),
    }
}

fn bound_keys(bound: &[(usize, String)]) -> Vec<(usize, &str)> {
    bound
        .iter()
        .map(|(index, key)| (*index, key.as_str()))
        .collect()
}

#[test]
fn extension_keys_never_take_a_built_in_or_earlier_key() {
    let shortcuts = [
        shortcut("Text", "count", Some("secondary-shift-m")),
        shortcut("Text", "save", Some("secondary-s")),
        shortcut("Other", "count", Some("cmd-shift-m")),
        shortcut("Other", "chord", Some("secondary-k m")),
        shortcut("Other", "free", Some("alt-f9")),
    ];
    let builtins = [taken("cmd-s", "Save"), taken("cmd-k", "Chord start")];
    let (bound, conflicts) = resolve(&shortcuts, &KeyOverrides::new(), KeyStyle::Mac, &builtins);
    assert_eq!(bound_keys(&bound), [(0, "cmd-shift-m"), (4, "alt-f9")]);
    let of = |index: usize| {
        shortcuts
            .get(index)
            .and_then(|shortcut| conflicts.get(&shortcut.id))
            .cloned()
            .unwrap_or_default()
    };
    assert_eq!(
        of(1),
        [ExtensionConflict {
            key: "secondary-s".into(),
            with: "Save".into()
        }]
    );
    assert_eq!(
        of(2),
        [ExtensionConflict {
            key: "cmd-shift-m".into(),
            with: "Text: count".into()
        }]
    );
    assert_eq!(of(3).first().map(|c| c.with.as_str()), Some("Chord start"));
    assert!(of(0).is_empty() && of(4).is_empty());
}

#[test]
fn user_keys_replace_the_default_and_are_checked_too() {
    let count = shortcut("Text", "count", Some("secondary-shift-m"));
    let upper = shortcut("Text", "upper", None);
    let mut overrides = KeyOverrides::new();
    overrides.insert(count.id.clone(), vec![]);
    overrides.insert(
        upper.id.clone(),
        vec!["secondary-u".into(), "secondary-p".into()],
    );
    let upper_id = upper.id.clone();
    let shortcuts = [count, upper];
    let (bound, conflicts) = resolve(
        &shortcuts,
        &overrides,
        KeyStyle::LinuxCtrl,
        &[taken("ctrl-p", "Quick Open")],
    );
    assert_eq!(bound_keys(&bound), [(1, "ctrl-u")]);
    assert_eq!(
        conflicts.get(&upper_id).map(Vec::len),
        Some(1),
        "{conflicts:?}"
    );
}

#[test]
fn edits_store_nothing_when_they_equal_the_default() {
    let with_default = shortcut("Text", "count", Some("secondary-shift-m"));
    assert_eq!(
        with_default.override_for(vec!["secondary-shift-m".into()]),
        None
    );
    assert_eq!(with_default.override_for(vec![]), Some(vec![]));
    let without = shortcut("Text", "about", None);
    assert_eq!(without.override_for(vec![]), None);
    assert_eq!(with_default.id, "extension:example.text/count");
    assert_eq!(with_default.title(), "Text: count");
}
