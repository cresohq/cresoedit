use std::collections::BTreeSet;

use creso_core::KeymapPreset;
use creso_kit::{Keystroke, OperatingSystem};

use super::{plain_key_bindings, styled_key_bindings};
use crate::actions::style::{KeyStyle, resolve_binding};
use crate::actions::{CURSOR_MOVEMENT, EDITOR_CONTEXT, Quit, SHORTCUT_SPECS, ToggleFullscreen};

const STYLES: [KeyStyle; 3] = [KeyStyle::Mac, KeyStyle::LinuxCtrl, KeyStyle::LinuxSuper];

/// The resolved `(keystroke, context)` pairs of a style's fixed bindings.
fn resolved(style: KeyStyle) -> Vec<(String, Option<&'static str>)> {
    styled_key_bindings(style, KeymapPreset::Default)
        .iter()
        .map(|binding| (resolve_binding(binding.key, style), binding.context))
        .collect()
}

fn binds(style: KeyStyle, key: &str, context: Option<&str>) -> bool {
    resolved(style)
        .iter()
        .any(|(bound, bound_context)| bound == key && *bound_context == context)
}

#[test]
fn shortcut_action_ids_are_unique_snake_case() {
    let mut seen = BTreeSet::new();
    for spec in SHORTCUT_SPECS {
        assert!(
            !spec.id.is_empty()
                && spec
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
            "action id must be snake_case: {}",
            spec.id
        );
        assert!(
            seen.insert(spec.id),
            "duplicate shortcut action id: {}",
            spec.id
        );
    }
}

#[test]
fn all_fixed_key_bindings_parse_cleanly() {
    assert_ne!(plain_key_bindings().len(), 0);
    for style in STYLES {
        let bindings = resolved(style);
        assert_ne!(bindings, Vec::new());
        for (key, _) in bindings {
            assert!(
                Keystroke::parse_with_os(&key, OperatingSystem::Linux).is_ok(),
                "invalid fixed keystroke under {style:?}: {key}"
            );
        }
    }
}

#[test]
fn the_mac_layout_keeps_its_keys_on_cmd_or_super() {
    for (style, main) in [(KeyStyle::Mac, "cmd"), (KeyStyle::LinuxSuper, "super")] {
        for (key, context) in [
            (format!("{main}-q"), None),
            (format!("{main}-m"), None),
            (format!("ctrl-{main}-f"), None),
            (format!("{main}-z"), Some(EDITOR_CONTEXT)),
            (format!("{main}-shift-z"), Some(EDITOR_CONTEXT)),
            (format!("shift-{main}-left"), Some(EDITOR_CONTEXT)),
            (format!("{main}-shift-v"), Some(EDITOR_CONTEXT)),
            ("ctrl-shift-v".to_owned(), Some(EDITOR_CONTEXT)),
        ] {
            assert!(binds(style, &key, context), "{style:?} lacks {key}");
        }
    }
    // macOS itself only gets what it had before the styles existed: no F11, and none of the
    // editing keys its editor component already binds.
    assert!(!binds(KeyStyle::Mac, "f11", None));
    assert!(!binds(KeyStyle::Mac, "cmd-c", Some(EDITOR_CONTEXT)));
}

#[test]
fn super_as_cmd_adds_the_mac_editing_keys_the_component_omits_on_linux() {
    for key in [
        "super-a",
        "super-c",
        "super-x",
        "super-v",
        "super-left",
        "super-right",
        "super-up",
        "super-down",
        "super-backspace",
        "alt-left",
        "alt-backspace",
    ] {
        assert!(
            binds(KeyStyle::LinuxSuper, key, Some(EDITOR_CONTEXT)),
            "{key}"
        );
        assert!(
            !binds(KeyStyle::LinuxCtrl, key, Some(EDITOR_CONTEXT)),
            "{key}"
        );
    }
    assert!(binds(KeyStyle::LinuxSuper, "f11", None));
}

#[test]
fn ctrl_style_uses_linux_conventions_for_the_mac_only_keys() {
    let style = KeyStyle::LinuxCtrl;
    for (key, context) in [
        ("ctrl-q", None),
        ("f11", None),
        ("ctrl-z", Some(EDITOR_CONTEXT)),
        ("ctrl-shift-z", Some(EDITOR_CONTEXT)),
        ("ctrl-shift-v", Some(EDITOR_CONTEXT)),
    ] {
        assert!(binds(style, key, context), "{key}");
    }
    // No minimize key (the window manager has one), no Ctrl+Alt+arrows (GNOME workspaces).
    for (key, _) in resolved(style) {
        assert!(!key.contains("super") && !key.contains("cmd"), "{key}");
        assert!(!key.starts_with("ctrl-alt-"), "{key}");
    }
    let quit = styled_key_bindings(style, KeymapPreset::Default)
        .into_iter()
        .find(|binding| binding.key == "ctrl-q");
    assert!(quit.is_some_and(|binding| binding.action.partial_eq(&Quit)));
    let fullscreen = styled_key_bindings(style, KeymapPreset::Default)
        .into_iter()
        .find(|binding| binding.key == "f11");
    assert!(fullscreen.is_some_and(|binding| binding.action.partial_eq(&ToggleFullscreen)));
}

#[test]
fn ctrl_v_pastes_in_the_agent_composer_on_macos_only() {
    let composer = Some("AgentComposer > Input");
    assert_eq!(
        binds(KeyStyle::Mac, "ctrl-v", composer),
        cfg!(target_os = "macos")
    );
    for style in STYLES {
        assert!(!binds(style, "ctrl-v", Some(EDITOR_CONTEXT)));
    }
}

#[test]
fn no_fixed_binding_triggers_a_customizable_action() {
    let fixed = plain_key_bindings()
        .iter()
        .map(|binding| binding.action().boxed_clone())
        .chain(STYLES.into_iter().flat_map(|style| {
            styled_key_bindings(style, KeymapPreset::Default)
                .into_iter()
                .map(|binding| binding.action)
        }))
        .collect::<Vec<_>>();
    // Cursor movement keeps the input component's keys on purpose (see `prebound_keys`).
    for spec in SHORTCUT_SPECS
        .iter()
        .filter(|spec| spec.category != CURSOR_MOVEMENT)
    {
        let action = (spec.build_action)();
        assert!(
            !fixed.iter().any(|bound| bound.partial_eq(action.as_ref())),
            "{} has a fixed key; make it one of its default keys instead",
            spec.id
        );
    }
}

#[test]
fn search_toggles_win_over_run_task_inside_the_search_fields()
-> Result<(), Box<dyn std::error::Error>> {
    use creso_kit::{KeyBinding, KeyContext, Keymap};

    use super::search_toggle_bindings;
    use crate::actions::{RunTask, ToggleSearchRegex};

    let contexts = [
        "TextFind",
        "TextFind > Input",
        "ProjectSearch",
        "ProjectSearch > Input",
    ];
    for (style, regex_key) in [
        (KeyStyle::Mac, "alt-cmd-r"),
        (KeyStyle::LinuxSuper, "alt-super-r"),
        (KeyStyle::LinuxCtrl, "alt-r"),
    ] {
        let toggles = search_toggle_bindings(style);
        assert_eq!(toggles.len(), 12);
        let regex_contexts: Vec<_> = toggles
            .iter()
            .filter(|binding| binding.action.partial_eq(&ToggleSearchRegex))
            .inspect(|binding| assert_eq!(resolve_binding(binding.key, style), regex_key))
            .filter_map(|binding| binding.context)
            .collect();
        assert_eq!(regex_contexts, contexts);

        // Run Task is a customizable shortcut on `⌥⌘R`, also in inputs; the toggles follow it.
        let mut bindings = vec![KeyBinding::new(regex_key, RunTask, Some(EDITOR_CONTEXT))];
        bindings.extend(
            contexts
                .iter()
                .map(|context| KeyBinding::new(regex_key, ToggleSearchRegex, Some(context))),
        );
        let keymap = Keymap::new(bindings);
        let key = [Keystroke::parse(regex_key)?];
        let first_action = |stack: &[KeyContext]| {
            let (bound, _) = keymap.bindings_for_input(&key, stack);
            bound.first().map(|binding| binding.action().boxed_clone())
        };
        for panel in ["FileFind TextFind", "ProjectSearch"] {
            let field = [
                KeyContext::parse(panel)?,
                KeyContext::parse(EDITOR_CONTEXT)?,
            ];
            assert!(
                first_action(&field).is_some_and(|action| action.partial_eq(&ToggleSearchRegex)),
                "{panel} under {style:?}"
            );
        }
        // The editor and a find bar without `TextFind` (no Regex toggle there) keep Run Task.
        let editor = [KeyContext::parse(EDITOR_CONTEXT)?];
        assert!(first_action(&editor).is_some_and(|action| action.partial_eq(&RunTask)));
        let plain_find = [
            KeyContext::parse("FileFind")?,
            KeyContext::parse(EDITOR_CONTEXT)?,
        ];
        assert!(first_action(&plain_find).is_some_and(|action| action.partial_eq(&RunTask)));
    }
    Ok(())
}
