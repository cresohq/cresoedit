//! The Emacs preset: required keys, kept defaults, and no new conflicts.

use std::collections::{BTreeMap, BTreeSet};

use creso_core::KeymapPreset;
use creso_kit::{Keystroke, NoAction};

use crate::actions::bindings::styled_key_bindings;
use crate::actions::defaults::default_keys_in;
use crate::actions::key_list::effective_keys_with;
use crate::actions::style::{KeyStyle, resolve_binding, same_binding};
use crate::actions::{EDITOR_CONTEXT, SHORTCUT_SPECS, ShortcutSpec};

const STYLES: [KeyStyle; 3] = [KeyStyle::Mac, KeyStyle::LinuxCtrl, KeyStyle::LinuxSuper];

/// The keys the issue asks for, by action.
const REQUIRED: &[(&str, &str)] = &[
    ("move_right", "ctrl-f"),
    ("move_left", "ctrl-b"),
    ("move_down", "ctrl-n"),
    ("move_up", "ctrl-p"),
    ("move_word_right", "alt-f"),
    ("move_word_left", "alt-b"),
    ("move_line_start", "ctrl-a"),
    ("move_line_end", "ctrl-e"),
    ("page_down", "ctrl-v"),
    ("page_up", "alt-v"),
    ("move_buffer_start", "alt-<"),
    ("move_buffer_end", "alt->"),
    ("delete_to_end_of_line", "ctrl-k"),
    ("save_file", "ctrl-x ctrl-s"),
    ("focus_other_pane", "ctrl-x o"),
    ("command_search", "alt-x"),
];

fn spec(id: &str) -> Option<&'static ShortcutSpec> {
    SHORTCUT_SPECS.iter().find(|spec| spec.id == id)
}

fn keys(spec: &ShortcutSpec, style: KeyStyle, preset: KeymapPreset) -> Vec<String> {
    effective_keys_with(spec, &BTreeMap::new(), style, preset)
        .iter()
        .map(|key| resolve_binding(key, style))
        .collect()
}

#[test]
fn every_required_emacs_key_is_bound_in_every_style() {
    for style in STYLES {
        for (id, key) in REQUIRED {
            let spec = spec(id);
            assert!(spec.is_some(), "{id} is a customizable action");
            let bound = spec.map(|spec| keys(spec, style, KeymapPreset::Emacs));
            assert!(
                bound.is_some_and(|keys| keys.iter().any(|bound| bound == key)),
                "{id} has {key} under {style:?}"
            );
        }
    }
}

#[test]
fn every_emacs_key_parses_including_the_chords() {
    for style in STYLES {
        for spec in SHORTCUT_SPECS {
            // As written in the table (`Keystroke::parse` wants `'static` text).
            let table = default_keys_in(spec, style, KeymapPreset::Emacs);
            // `secondary-` keys are resolved first; the Emacs keys never use it.
            for key in table.iter().filter(|key| !key.contains("secondary")) {
                let parsed = key
                    .split(' ')
                    .all(|stroke| Keystroke::parse(stroke).is_ok());
                assert!(parsed, "{} {key} under {style:?}", spec.id);
            }
        }
    }
    assert_eq!(
        resolve_binding("ctrl-x ctrl-s", KeyStyle::Mac),
        "ctrl-x ctrl-s"
    );
}

#[test]
fn the_macos_layout_keeps_every_default_key() {
    for style in [KeyStyle::Mac, KeyStyle::LinuxSuper] {
        for spec in SHORTCUT_SPECS {
            let emacs = keys(spec, style, KeymapPreset::Emacs);
            for key in keys(spec, style, KeymapPreset::Default) {
                assert!(
                    emacs.iter().any(|kept| same_binding(kept, &key, style)),
                    "{} keeps {key} under {style:?}",
                    spec.id
                );
            }
        }
    }
}

/// Whether two actions can see the same key: global shortcuts reach every view, and the input
/// contexts (`Input`, `Input && mode == editor`, `AgentComposer > Input`) share the editor.
fn overlap(a: &[Option<&str>], b: &[Option<&str>]) -> bool {
    let input = |ctx: Option<&str>| ctx.is_some_and(|ctx| ctx.contains(EDITOR_CONTEXT));
    a.iter().any(|x| {
        b.iter()
            .any(|y| x.is_none() || y.is_none() || x == y || (input(*x) && input(*y)))
    })
}

/// Same key, or one key starts the other's chord.
fn collide(a: &str, b: &str) -> bool {
    a == b || b.starts_with(&format!("{a} ")) || a.starts_with(&format!("{b} "))
}

/// Pairs of actions (or fixed editor bindings) that share a key under `style` and `preset`.
fn conflicts(style: KeyStyle, preset: KeymapPreset) -> BTreeSet<(String, String, String)> {
    let mut assigned: Vec<(String, Vec<Option<&str>>, String)> = Vec::new();
    for spec in SHORTCUT_SPECS {
        for key in keys(spec, style, preset) {
            assigned.push((spec.id.to_owned(), spec.contexts.to_vec(), key));
        }
    }
    let fixed: Vec<_> = styled_key_bindings(style, preset).into_iter().collect();
    for binding in &fixed {
        if binding.action.as_any().is::<NoAction>() || binding.context.is_none() {
            continue;
        }
        let name = format!("fixed {}", binding.action.name());
        let key = resolve_binding(binding.key, style);
        assigned.push((name, vec![binding.context], key));
    }
    let mut found = BTreeSet::new();
    for (i, (a, a_ctx, a_key)) in assigned.iter().enumerate() {
        for (b, b_ctx, b_key) in assigned.iter().skip(i + 1) {
            if a != b && overlap(a_ctx, b_ctx) && collide(a_key, b_key) {
                found.insert((a.clone(), b.clone(), format!("{a_key} / {b_key}")));
            }
        }
    }
    found
}

#[test]
fn the_emacs_preset_adds_no_conflicts() {
    for style in STYLES {
        let before = conflicts(style, KeymapPreset::Default);
        let added: Vec<_> = conflicts(style, KeymapPreset::Emacs)
            .difference(&before)
            .cloned()
            .collect();
        assert!(added.is_empty(), "{style:?}: {added:?}");
    }
}

#[test]
fn linux_ctrl_moves_the_colliding_actions_to_emacs_keys() {
    let style = KeyStyle::LinuxCtrl;
    for (id, key) in [
        ("find_in_file", "ctrl-s"),
        ("save_file", "ctrl-x ctrl-s"),
        ("close_tab", "ctrl-x k"),
        ("quick_open", "ctrl-x b"),
    ] {
        let bound = spec(id).map(|spec| keys(spec, style, KeymapPreset::Emacs));
        assert!(
            bound.is_some_and(|keys| keys.contains(&key.to_owned())),
            "{id}"
        );
    }
    let find = spec("find_in_file").map(|spec| keys(spec, style, KeymapPreset::Emacs));
    assert!(find.is_some_and(|keys| !keys.contains(&String::from("ctrl-f"))));
}

#[test]
fn overrides_stay_when_switching_presets() {
    let mut overrides = BTreeMap::new();
    overrides.insert(String::from("move_right"), vec![String::from("ctrl-l")]);
    overrides.insert(String::from("save_file"), vec![String::from("secondary-s")]);
    for style in STYLES {
        for id in ["move_right", "save_file"] {
            let Some(spec) = spec(id) else {
                continue;
            };
            let default = effective_keys_with(spec, &overrides, style, KeymapPreset::Default);
            let emacs = effective_keys_with(spec, &overrides, style, KeymapPreset::Emacs);
            assert_eq!(default, emacs, "{id} under {style:?}");
            assert_eq!(Some(&default), overrides.get(id));
        }
    }
}
