//! Shortcut keystroke formatting, fixed and customizable key binding registration, and keymap tests.

use gpui_kit::component::input::{
    Paste, Redo, SelectToEndOfLine, SelectToNextWordEnd, SelectToPreviousWordStart,
    SelectToStartOfLine, Undo,
};
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui_kit::{Action, App, KeyBinding, KeyBindingContextPredicate, Keystroke, NoAction};
use tracing::warn;

use super::{BoundShortcutKey, QuickOpen, SHORTCUT_SPECS, effective_shortcut};
use super::{
    CloseFileFind, CycleFindField, DismissModal, EDITOR_CONTEXT, MODAL_LIST_CONTEXT,
    MinimizeWindow, ModalSelectNext, ModalSelectPrev, NextTab, PrevTab, Quit, SIDEBAR_TREE_CONTEXT,
    SidebarDeleteSelected, SidebarExtendNext, SidebarExtendPrev, SidebarSelectNext,
    SidebarSelectPrev, TERMINAL_CONTEXT, TerminalSendBackTab, TerminalSendTab, ToggleFullscreen,
    ToggleLineComment, ZoomIn,
};

/// Converts a captured live GPUI [`Keystroke`] into a canonical keybinding string (e.g.
/// `"cmd-shift-p"`). Returns `None` for bare modifier presses.
pub(crate) fn keystroke_to_binding_string(keystroke: &Keystroke) -> Option<String> {
    let key = keystroke.key.trim().to_ascii_lowercase();
    if key.is_empty()
        || matches!(
            key.as_str(),
            "shift"
                | "control"
                | "ctrl"
                | "alt"
                | "option"
                | "platform"
                | "command"
                | "cmd"
                | "meta"
                | "super"
                | "win"
                | "fn"
                | "capslock"
        )
    {
        return None;
    }

    let mut parts: Vec<&str> = Vec::with_capacity(6);
    if keystroke.modifiers.control {
        parts.push("ctrl");
    }
    if keystroke.modifiers.platform {
        parts.push("cmd");
    }
    if keystroke.modifiers.alt {
        parts.push("alt");
    }
    if keystroke.modifiers.shift {
        parts.push("shift");
    }
    if keystroke.modifiers.function {
        parts.push("fn");
    }
    parts.push(&key);
    Some(parts.join("-"))
}

/// Formats a GPUI keybinding string (e.g. `"cmd-shift-p"`) into a compact macOS glyph badge
/// (`"⌘⇧P"`).
pub(crate) fn format_shortcut_display(binding: &str) -> String {
    let trimmed = binding.trim();
    if trimmed.is_empty() {
        return String::from("Unbound");
    }
    if trimmed == "-" {
        return String::from("-");
    }

    let (modifier_str, key_part) = trimmed.strip_suffix("--").map_or_else(
        || {
            trimmed
                .rsplit_once('-')
                .map_or((None, trimmed), |(prefix, key)| (Some(prefix), key))
        },
        |prefix| (Some(prefix), "-"),
    );

    let mut out = String::new();
    if let Some(mods) = modifier_str {
        for part in mods.split('-').filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => out.push('⌃'),
                "alt" | "option" => out.push('⌥'),
                "shift" => out.push('⇧'),
                "cmd" | "super" | "win" | "secondary" => out.push('⌘'),
                "fn" => out.push_str("fn "),
                other => {
                    out.push_str(other);
                    out.push('-');
                }
            }
        }
    }

    let key_label = match key_part.to_ascii_lowercase().as_str() {
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "enter" | "return" => "↩".to_owned(),
        "backspace" => "⌫".to_owned(),
        "delete" => "⌦".to_owned(),
        "tab" => "⇥".to_owned(),
        "escape" => "Esc".to_owned(),
        "space" => "Space".to_owned(),
        other => other.to_ascii_uppercase(),
    };
    out.push_str(&key_label);
    out
}

pub(super) fn fixed_key_bindings() -> Vec<KeyBinding> {
    vec![
        // Application & Window controls
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-m", MinimizeWindow, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullscreen, None),
        // Modal & Find navigation
        KeyBinding::new("escape", DismissModal, None),
        KeyBinding::new("escape", CloseFileFind, Some("FileFind")),
        KeyBinding::new("escape", CloseFileFind, Some("FileFind && Input")),
        KeyBinding::new("tab", CycleFindField, Some("FileFind && Input")),
        KeyBinding::new("shift-tab", CycleFindField, Some("FileFind && Input")),
        // Zoom keyboard layout aliases (US & German QWERTZ)
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-shift-=", ZoomIn, None),
        // Standard macOS Option+Cmd+Left/Right tab cycling aliases alongside Ctrl+Tab
        KeyBinding::new("cmd-alt-right", NextTab, None),
        KeyBinding::new("cmd-alt-left", PrevTab, None),
        // Toggle Line Comment keyboard layout aliases (German QWERTZ Shift+7 = `/`)
        KeyBinding::new(
            "cmd-shift-/",
            ToggleLineComment,
            Some("Input && mode == editor"),
        ),
        KeyBinding::new(
            "cmd-shift-7",
            ToggleLineComment,
            Some("Input && mode == editor"),
        ),
        // Reinforced macOS editor selection/history bindings
        KeyBinding::new(
            "shift-alt-left",
            SelectToPreviousWordStart,
            Some(EDITOR_CONTEXT),
        ),
        KeyBinding::new("shift-alt-right", SelectToNextWordEnd, Some(EDITOR_CONTEXT)),
        KeyBinding::new("shift-cmd-left", SelectToStartOfLine, Some(EDITOR_CONTEXT)),
        KeyBinding::new("shift-cmd-right", SelectToEndOfLine, Some(EDITOR_CONTEXT)),
        KeyBinding::new("cmd-z", Undo, Some(EDITOR_CONTEXT)),
        KeyBinding::new("cmd-shift-z", Redo, Some(EDITOR_CONTEXT)),
        #[cfg(target_os = "macos")]
        KeyBinding::new("ctrl-v", Paste, Some("AgentComposer > Input")),
        // Plain-text paste (agent composer skips attachments when Shift is held)
        KeyBinding::new("cmd-shift-v", Paste, Some(EDITOR_CONTEXT)),
        KeyBinding::new("ctrl-shift-v", Paste, Some(EDITOR_CONTEXT)),
        // Sidebar navigation & history bindings
        KeyBinding::new("delete", SidebarDeleteSelected, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("cmd-z", Undo, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("cmd-shift-z", Redo, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("up", SidebarSelectPrev, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("down", SidebarSelectNext, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("shift-up", SidebarExtendPrev, Some(SIDEBAR_TREE_CONTEXT)),
        KeyBinding::new("shift-down", SidebarExtendNext, Some(SIDEBAR_TREE_CONTEXT)),
        // Terminal Tab completion (overrides Root's global focus-next Tab binding)
        KeyBinding::new("tab", TerminalSendTab, Some(TERMINAL_CONTEXT)),
        KeyBinding::new("shift-tab", TerminalSendBackTab, Some(TERMINAL_CONTEXT)),
        // Modal list navigation (Spotlight Quick Open, Branch Switcher)
        KeyBinding::new("up", ModalSelectPrev, Some(MODAL_LIST_CONTEXT)),
        KeyBinding::new("down", ModalSelectNext, Some(MODAL_LIST_CONTEXT)),
        KeyBinding::new("up", ModalSelectPrev, Some("ModalList && Input")),
        KeyBinding::new("down", ModalSelectNext, Some("ModalList && Input")),
    ]
}

/// Applies updated customizable shortcut bindings live, unbinding previously bound keys via
/// [`NoAction`] so changed shortcuts take effect immediately without restarting.
pub(crate) fn apply_customizable_keybindings(
    overrides: &BTreeMap<String, String>,
    previously_bound: &[BoundShortcutKey],
    cx: &mut App,
) -> Vec<BoundShortcutKey> {
    let mut bindings = Vec::new();

    for (old_key, ctx) in previously_bound {
        if let Some(binding) = load_binding(old_key, Box::new(NoAction), *ctx, cx) {
            bindings.push(binding);
        }
    }

    let mut newly_bound = Vec::new();
    for spec in SHORTCUT_SPECS {
        let key = effective_shortcut(spec, overrides);
        if key.is_empty() {
            continue;
        }
        for &ctx in spec.contexts {
            if let Some(binding) = load_binding(&key, (spec.build_action)(), ctx, cx) {
                bindings.push(binding);
                newly_bound.push((key.clone(), ctx));
            }
        }
    }

    // Keep convenient secondary alias `cmd-p` for Quick Open when user hasn't customized it.
    if !overrides.contains_key("quick_open")
        && let Some(binding) = load_binding("cmd-p", Box::new(QuickOpen), None, cx)
    {
        bindings.push(binding);
        newly_bound.push((String::from("cmd-p"), None));
    }

    cx.bind_keys(bindings);
    newly_bound
}

fn load_binding(
    keystroke: &str,
    action: Box<dyn Action>,
    context: Option<&str>,
    cx: &App,
) -> Option<KeyBinding> {
    let predicate = match context {
        Some(raw) => match KeyBindingContextPredicate::parse(raw) {
            Ok(parsed) => Some(Rc::new(parsed)),
            Err(err) => {
                warn!(context = raw, ?err, "Invalid keybinding context predicate");
                return None;
            }
        },
        None => None,
    };
    match KeyBinding::load(keystroke, action, predicate, false, None, cx) {
        Ok(binding) => Some(binding),
        Err(err) => {
            warn!(keystroke, ?err, "Ignoring invalid shortcut keystroke");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Keystroke, Modifiers};

    use super::{fixed_key_bindings, format_shortcut_display, keystroke_to_binding_string};
    use crate::actions::SHORTCUT_SPECS;

    #[test]
    fn shortcut_action_ids_are_unique_snake_case() {
        let mut seen = std::collections::BTreeSet::new();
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
    fn all_default_key_bindings_parse_cleanly() {
        let bindings = fixed_key_bindings();
        assert!(!bindings.is_empty());
        for spec in SHORTCUT_SPECS {
            if !spec.default_key.is_empty() {
                assert!(
                    Keystroke::parse(spec.default_key).is_ok(),
                    "invalid default keystroke for {}: {}",
                    spec.id,
                    spec.default_key
                );
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn ctrl_v_pastes_in_the_agent_composer() -> Result<(), Box<dyn std::error::Error>> {
        use super::Paste;
        use crate::actions::{AGENT_COMPOSER_CONTEXT, EDITOR_CONTEXT};
        use gpui_kit::{KeyContext, Keymap};

        let keymap = Keymap::new(fixed_key_bindings());
        let context = [
            KeyContext::parse(AGENT_COMPOSER_CONTEXT)?,
            KeyContext::parse(EDITOR_CONTEXT)?,
        ];
        let keys = [Keystroke::parse("ctrl-v")?];
        let (bindings, _) = keymap.bindings_for_input(&keys, &context);
        assert!(
            bindings
                .iter()
                .any(|binding| binding.action().partial_eq(&Paste))
        );
        let (bindings, _) = keymap.bindings_for_input(&keys, &[KeyContext::parse(EDITOR_CONTEXT)?]);
        assert!(bindings.is_empty());
        Ok(())
    }

    #[test]
    fn shortcut_display_and_capture_formatting_work_cleanly() {
        assert_eq!(format_shortcut_display("cmd-shift-p"), "⌘⇧P");
        assert_eq!(format_shortcut_display("alt-up"), "⌥↑");
        assert_eq!(format_shortcut_display("cmd--"), "⌘-");
        assert_eq!(format_shortcut_display(""), "Unbound");

        let ks = Keystroke {
            modifiers: Modifiers {
                platform: true,
                shift: true,
                ..Modifiers::none()
            },
            key: String::from("k"),
            key_char: None,
        };
        assert_eq!(
            keystroke_to_binding_string(&ks),
            Some(String::from("cmd-shift-k"))
        );

        let bare_mod = Keystroke {
            modifiers: Modifiers {
                platform: true,
                ..Modifiers::none()
            },
            key: String::from("platform"),
            key_char: None,
        };
        assert_eq!(keystroke_to_binding_string(&bare_mod), None);
    }
}
