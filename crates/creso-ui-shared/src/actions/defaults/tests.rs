//! Pins the default keys to the keys that triggered each action before actions had key lists.

use creso_core::KeymapPreset;
use gpui_kit::{KeybindingKeystroke, Keystroke, OperatingSystem};

use super::default_keys;
use crate::actions::SHORTCUT_SPECS;
use crate::actions::bindings::{plain_key_bindings, styled_key_bindings};
use crate::actions::style::{KeyStyle, resolve_binding, same_binding};

const STYLES: &[KeyStyle] = &[KeyStyle::Mac, KeyStyle::LinuxCtrl, KeyStyle::LinuxSuper];
const MAC_LAYOUT: &[KeyStyle] = &[KeyStyle::Mac, KeyStyle::LinuxSuper];
const CTRL: &[KeyStyle] = &[KeyStyle::LinuxCtrl];
const MAC: &[KeyStyle] = &[KeyStyle::Mac];
const LINUX_SUPER: &[KeyStyle] = &[KeyStyle::LinuxSuper];

/// The one catalog default of every action before key lists, macOS layout.
const SINGLE_DEFAULTS: &[(&str, &str)] = &[
    ("quick_open", "secondary-t"),
    ("focus_project_search", "secondary-shift-f"),
    ("toggle_project_manager", "secondary-shift-p"),
    ("toggle_git_panel", "secondary-shift-g"),
    ("toggle_outline_panel", "secondary-shift-e"),
    ("open_branch_switcher", "secondary-shift-b"),
    ("open_settings", "secondary-,"),
    ("open_theme_picker", "secondary-shift-k"),
    ("toggle_theme", "secondary-shift-t"),
    ("new_window", "secondary-shift-n"),
    ("new_tab", "secondary-n"),
    ("open_file", "secondary-o"),
    ("open_folder", "secondary-shift-o"),
    ("save_file", "secondary-s"),
    ("save_file_as", "secondary-shift-s"),
    ("close_tab", "secondary-w"),
    ("reopen_closed_tab", "secondary-shift-w"),
    ("close_window", "secondary-alt-w"),
    ("next_tab", "ctrl-tab"),
    ("prev_tab", "ctrl-shift-tab"),
    ("select_next_occurrence", "secondary-d"),
    ("select_all_occurrences", "secondary-ctrl-g"),
    ("add_cursor_above", "secondary-alt-up"),
    ("add_cursor_below", "secondary-alt-down"),
    ("format_document", "alt-shift-f"),
    ("fold", "alt-secondary-["),
    ("unfold", "alt-secondary-]"),
    ("fold_all", "secondary-k secondary-0"),
    ("unfold_all", "secondary-k secondary-j"),
    ("toggle_line_comment", "secondary-/"),
    ("go_to_definition", "f12"),
    ("edit_color_at_cursor", "secondary-shift-c"),
    ("show_completions", "ctrl-space"),
    ("find_in_file", "secondary-f"),
    ("move_line_up", "alt-up"),
    ("move_line_down", "alt-down"),
    ("duplicate_line_up", "alt-shift-up"),
    ("duplicate_line_down", "alt-shift-down"),
    ("toggle_soft_wrap", "alt-z"),
    ("toggle_show_whitespace", ""),
    ("toggle_minimap", ""),
    ("toggle_autosave", ""),
    ("toggle_sidebar", "secondary-b"),
    ("toggle_sidebar_position", ""),
    ("toggle_agent_dock", "secondary-l"),
    ("toggle_agent_fullscreen", "secondary-i"),
    ("attach_selection_to_agent", "secondary-shift-l"),
    ("steer_agent_prompt", "secondary-enter"),
    ("toggle_terminal", "secondary-y"),
    ("run_task", "secondary-alt-r"),
    ("toggle_split_editor", "secondary-\\"),
    ("zoom_in", "secondary-+"),
    ("zoom_out", "secondary--"),
    ("zoom_reset", "secondary-0"),
    ("refresh_explorer", "secondary-shift-r"),
    ("sidebar_rename", "enter"),
    ("sidebar_delete", "secondary-backspace"),
    ("sidebar_duplicate", "secondary-d"),
    ("sidebar_copy", "secondary-c"),
    ("sidebar_paste", "secondary-v"),
];

/// The single defaults that differed under the Linux Ctrl style.
const SINGLE_CTRL_DEFAULTS: &[(&str, &str)] = &[
    ("select_all_occurrences", "ctrl-f2"),
    ("add_cursor_above", "ctrl-shift-up"),
    ("add_cursor_below", "ctrl-shift-down"),
    ("toggle_terminal", "ctrl-j"),
    ("go_back", "alt-left"),
    ("go_forward", "alt-right"),
];

/// Further keys of the same action: Quick Open's hidden alias and fixed bindings.
const FURTHER_KEYS: &[(&str, &[KeyStyle], &str)] = &[
    ("quick_open", STYLES, "secondary-p"),
    ("zoom_in", STYLES, "secondary-="),
    ("zoom_in", STYLES, "secondary-shift-="),
    ("toggle_line_comment", STYLES, "secondary-shift-/"),
    ("toggle_line_comment", STYLES, "secondary-shift-7"),
    ("sidebar_delete", STYLES, "delete"),
    ("next_tab", MAC_LAYOUT, "secondary-alt-right"),
    ("prev_tab", MAC_LAYOUT, "secondary-alt-left"),
    ("next_tab", CTRL, "ctrl-pagedown"),
    ("prev_tab", CTRL, "ctrl-pageup"),
    // Cursor movement: the keys the input component (and the macOS layout on Super) bind.
    ("move_word_left", LINUX_SUPER, "ctrl-left"),
    ("move_word_right", LINUX_SUPER, "ctrl-right"),
    ("move_line_start", MAC_LAYOUT, "home"),
    ("move_line_start", MAC, "ctrl-a"),
    ("move_line_end", MAC_LAYOUT, "end"),
    ("move_line_end", MAC, "ctrl-e"),
    ("move_buffer_start", LINUX_SUPER, "ctrl-home"),
    ("move_buffer_end", LINUX_SUPER, "ctrl-end"),
];

/// Actions added since, with their one default.
const NEW_ACTIONS: &[(&str, &str)] = &[
    ("open_creso_pilot", "secondary-alt-p"),
    ("go_back", "ctrl--"),
    ("go_forward", "ctrl-shift--"),
    ("find_in_terminal", "secondary-f"),
    ("edit_with_agent", "secondary-shift-i"),
    ("command_search", ""),
    ("focus_other_pane", ""),
    ("connect_ssh_host", ""),
    ("show_problems", ""),
    ("find_references", "shift-f12"),
    ("rename_symbol", "f2"),
    ("next_conflict", ""),
    ("previous_conflict", ""),
    ("accept_current", ""),
    ("accept_incoming", ""),
    ("accept_both", ""),
    ("resolve_conflict", ""),
    ("resolve_all_conflicts", ""),
    ("move_left", "left"),
    ("move_right", "right"),
    ("move_up", "up"),
    ("move_down", "down"),
    ("move_word_left", "alt-left"),
    ("move_word_right", "alt-right"),
    ("move_line_start", "secondary-left"),
    ("move_line_end", "secondary-right"),
    ("move_buffer_start", "secondary-up"),
    ("move_buffer_end", "secondary-down"),
    ("page_up", "pageup"),
    ("page_down", "pagedown"),
    ("delete_to_end_of_line", "secondary-delete"),
];

/// Actions added since whose one default differs under the Linux Ctrl style.
const NEW_CTRL_DEFAULTS: &[(&str, &str)] = &[
    ("find_in_terminal", "ctrl-shift-f"),
    ("move_word_left", "ctrl-left"),
    ("move_word_right", "ctrl-right"),
    ("move_line_start", "home"),
    ("move_line_end", "end"),
    ("move_buffer_start", "ctrl-home"),
    ("move_buffer_end", "ctrl-end"),
    ("delete_to_end_of_line", ""),
];

/// The keys `id` had under `style` before key lists, resolved.
fn keys_before(id: &str, style: KeyStyle) -> Option<Vec<String>> {
    let lookup = |table: &[(&str, &'static str)]| {
        table
            .iter()
            .find(|(known, _)| *known == id)
            .map(|(_, key)| *key)
    };
    let ctrl = (style == KeyStyle::LinuxCtrl)
        .then(|| lookup(SINGLE_CTRL_DEFAULTS).or_else(|| lookup(NEW_CTRL_DEFAULTS)))
        .flatten();
    let first = ctrl
        .or_else(|| lookup(SINGLE_DEFAULTS))
        .or_else(|| lookup(NEW_ACTIONS))?;
    let further = FURTHER_KEYS
        .iter()
        .filter(|(known, styles, _)| *known == id && styles.contains(&style))
        .map(|(_, _, key)| *key);
    Some(
        std::iter::once(first)
            .filter(|key| !key.is_empty())
            .chain(further)
            .map(|key| resolve_binding(key, style))
            .collect(),
    )
}

#[test]
fn defaults_bind_exactly_the_keys_of_before_in_every_style() {
    for &style in STYLES {
        for spec in SHORTCUT_SPECS {
            let actual: Vec<String> = default_keys(spec, style)
                .iter()
                .map(|key| resolve_binding(key, style))
                .collect();
            assert_eq!(
                Some(actual),
                keys_before(spec.id, style),
                "{} under {style:?}",
                spec.id
            );
        }
        for (id, _) in SINGLE_DEFAULTS {
            assert!(
                SHORTCUT_SPECS.iter().any(|spec| spec.id == *id),
                "{id} left the catalog"
            );
        }
    }
}

/// Asserts that no other default key, fixed binding, or style binding takes `key` under `style`.
fn assert_default_is_free(
    id: &str,
    key: &str,
    style: KeyStyle,
) -> Result<(), Box<dyn std::error::Error>> {
    for spec in SHORTCUT_SPECS.iter().filter(|spec| spec.id != id) {
        for other in default_keys(spec, style) {
            assert!(
                !same_binding(other, key, style),
                "{id} and {} under {style:?}",
                spec.id
            );
        }
    }
    for binding in styled_key_bindings(style, KeymapPreset::Default) {
        assert!(
            !same_binding(binding.key, key, style),
            "{id} under {style:?}"
        );
    }
    let resolved = [KeybindingKeystroke::from_keystroke(
        Keystroke::parse_with_os(&resolve_binding(key, style), OperatingSystem::Linux)?,
    )];
    for binding in plain_key_bindings() {
        assert_ne!(
            binding.keystrokes(),
            resolved.as_slice(),
            "{id} under {style:?}"
        );
    }
    Ok(())
}

#[test]
fn the_pilot_default_is_free_in_every_style() -> Result<(), Box<dyn std::error::Error>> {
    for &style in STYLES {
        assert_default_is_free("open_creso_pilot", "secondary-alt-p", style)?;
    }
    Ok(())
}

#[test]
fn the_edit_with_agent_default_is_free_in_every_style() -> Result<(), Box<dyn std::error::Error>> {
    for &style in STYLES {
        assert_default_is_free("edit_with_agent", "secondary-shift-i", style)?;
    }
    Ok(())
}

#[test]
fn the_navigation_defaults_are_free_in_every_style() -> Result<(), Box<dyn std::error::Error>> {
    for &style in STYLES {
        assert_default_is_free("find_references", "shift-f12", style)?;
        assert_default_is_free("rename_symbol", "f2", style)?;
    }
    Ok(())
}

#[test]
fn the_go_back_and_forward_defaults_are_free_in_every_style()
-> Result<(), Box<dyn std::error::Error>> {
    for &style in STYLES {
        for id in ["go_back", "go_forward"] {
            let spec = SHORTCUT_SPECS
                .iter()
                .find(|spec| spec.id == id)
                .ok_or("missing spec")?;
            for key in default_keys(spec, style) {
                assert_default_is_free(id, key, style)?;
            }
        }
    }
    Ok(())
}
