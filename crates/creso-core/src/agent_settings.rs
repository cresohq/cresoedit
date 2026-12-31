//! Which `config.toml` settings an agent may read and propose changing through CresoEdit's
//! built-in MCP server, and checking one proposed value.
//!
//! Security-sensitive settings stay manual ([`PROTECTED_KEYS`]): an agent that read a malicious
//! repository must not open remote access, change the commit identity, widen its own
//! permissions, or add commands that run automatically later. They are left out of what agents
//! read and refused as changes. Window layout and other remembered state is not a setting.

mod json_path;
mod suggest;

pub use json_path::{get_path, patch, set_path, values_match};

use serde_json::{Map, Value};

use crate::AppConfig;

/// A group of settings an agent can read at once (`get_settings` with `section`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsSection {
    /// Id the agent names the section by.
    pub id: &'static str,
    /// Top-level `config.toml` keys in the section.
    pub keys: &'static [&'static str],
}

/// Every setting agents may read and change, by section.
pub const SECTIONS: &[SettingsSection] = &[
    SettingsSection {
        id: "editor",
        keys: &[
            "tab_size",
            "indent_with_tabs",
            "soft_wrap",
            "soft_wrap_extensions",
            "show_whitespace",
            "indent_guides",
            "color_picker_extensions",
            "minimap",
            "minimap_width",
            "symbol_navigation",
            "symbol_completions",
            "bracket_pair_colors",
            "surround_selection",
            "sticky_scroll",
            "sticky_scroll_max_lines",
            "editorconfig",
            "snippets",
            "todo_markers",
            "find_mode",
            "autosave",
            "autosave_timing",
        ],
    },
    SettingsSection {
        id: "appearance",
        keys: &[
            "theme_id",
            "icon_pack",
            "folder_icon_style",
            "app_icon",
            "sidebar_position",
            "outline_sidebar",
            "clock_format",
            "show_tab_icons",
            "show_tab_close_button",
            "show_tab_bar_new_button",
            "preview_tabs",
            "image_toolbar_position",
            "status_bar",
        ],
    },
    SettingsSection {
        id: "font",
        keys: &["editor_font_family", "font_size", "agent_input_font_size"],
    },
    SettingsSection {
        id: "files",
        keys: &[
            "confirm_delete",
            "explorer_respect_gitignore",
            "explorer_animate_drags",
            "file_display",
            "local_history",
            "autoplay_videos",
            "extension_editor_recovery",
        ],
    },
    SettingsSection {
        id: "languages",
        keys: &[
            "format_on_save",
            "formatters",
            "suggest_language_packs",
            "extension_language_tools",
            "extension_decorations",
        ],
    },
    SettingsSection {
        id: "agents",
        keys: &[
            "planned_messages_enabled",
            "continue_after_usage_limit",
            "handoff_changed_files",
            "import_chats_on_add",
            "agent_lower_priority",
            "notify_agent_questions",
            "confirm_quit_with_agents",
            "routines_enabled",
            "agent_file_mentions",
            "agent_prompt_suggestions",
            "agent_message_times",
            "agent_chat_tips",
            "agent_tooltip_title_chars",
            "ai_workspace",
            "agent_fullscreen_split",
            "agent_chat_tabs_compact",
            "commit_message_agent",
            "inline_edit_agent",
            "inline_edit_model",
        ],
    },
    SettingsSection {
        id: "git",
        keys: &["git", "github_post_agent_reviews"],
    },
    SettingsSection {
        id: "terminal",
        keys: &["terminal"],
    },
    SettingsSection {
        id: "speech",
        keys: &[
            "speech_model",
            "speech_locale",
            "speech_vocabulary",
            "read_aloud",
            "voice",
            "voice_speed",
        ],
    },
    SettingsSection {
        id: "application",
        keys: &[
            "language",
            "keep_awake",
            "log_level",
            "shortcut_style",
            "capture_desktop_shortcuts",
        ],
    },
];

/// Settings agents may neither read nor change (see the module docs).
pub const PROTECTED_KEYS: &[&str] = &[
    "remote",
    "git_profiles",
    "git_profile_bindings",
    "user_mcp_servers",
    "agent_delegation",
    "auto_check_updates",
    "auto_check_extension_updates",
    "auto_update_agent_clis",
    "cresoedit_mcp_server",
    "agent_setup_changes",
    "agent_setup_mcp_servers",
    "terminal_shell",
    "local_formatters",
];

/// Settings changed through their own kind of change, with the hint for the agent.
const OTHER_CHANGE_KEYS: &[(&str, &str)] = &[
    ("keybindings", "a `keybinding` change"),
    ("keymap_preset", "a `keybinding` change with `preset`"),
    ("prompt_skills", "a `skill` change"),
    (
        "extension_settings",
        "an `extension` change with `action: \"setting\"`",
    ),
];

/// Remembered state and window layout: stored in `config.toml` but not settings.
pub const INTERNAL_KEYS: &[&str] = &[
    "schema_version",
    "last_dark_theme",
    "last_light_theme",
    "extension_decorations_hidden",
    "formatter_prompts_dismissed",
    "language_prompts_dismissed",
    "remote_helper_declined",
    "chat_tips",
    "sidebar_width",
    "sidebar_visible",
    "agent_dock_visible",
    "agent_dock_width",
    "agent_rail_collapsed",
    "ui_scale",
    "terminal_height",
    "git_panel_workspaces",
    "onboarding_completed",
    "extension_status_hidden",
    "github_stars_hidden",
];

/// Whether an agent may change a setting key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAccess {
    /// A setting agents may change.
    Allowed,
    /// Security-sensitive: only the user changes it.
    Protected,
    /// Changed through another kind of change (the hint names it).
    OtherChange(&'static str),
    /// Not a setting.
    Unknown,
}

/// `key` without a leading section id, as agents write keys they read with `get_settings`
/// (`font.font_size` → `font_size`). Other keys come back unchanged.
///
/// The prefix is only dropped when the rest starts with a key of that section or a key agents
/// cannot change this way (so it is refused with the right reason): `git` and `terminal` are
/// also settings with nested values, and `terminal.font_size` stays the terminal's font size.
/// Repeated prefixes are all dropped, so the result never changes when stripped again.
#[must_use]
pub fn setting_key(key: &str) -> &str {
    let mut key = key;
    while let Some(rest) = strip_section(key) {
        key = rest;
    }
    key
}

/// `key` after its leading section id, when that is followed by a key [`setting_key`] accepts.
fn strip_section(key: &str) -> Option<&str> {
    let (first, rest) = key.split_once('.')?;
    let section = SECTIONS.iter().find(|section| section.id == first)?;
    let rest_top = rest.split('.').next().unwrap_or_default();
    let refused_key = PROTECTED_KEYS.contains(&rest_top)
        || OTHER_CHANGE_KEYS.iter().any(|(name, _)| *name == rest_top);
    (section.keys.contains(&rest_top) || refused_key).then_some(rest)
}

/// How an agent may treat `key` (dotted keys are judged by their first part after
/// [`setting_key`]).
#[must_use]
pub fn key_access(key: &str) -> KeyAccess {
    let top = setting_key(key).split('.').next().unwrap_or_default();
    if PROTECTED_KEYS.contains(&top) {
        return KeyAccess::Protected;
    }
    if let Some((_, hint)) = OTHER_CHANGE_KEYS.iter().find(|(name, _)| *name == top) {
        return KeyAccess::OtherChange(hint);
    }
    if SECTIONS.iter().any(|section| section.keys.contains(&top)) {
        KeyAccess::Allowed
    } else {
        KeyAccess::Unknown
    }
}

/// The message refusing a change of `key`, or `None` when agents may change it.
#[must_use]
pub fn refusal(key: &str) -> Option<String> {
    match key_access(key) {
        KeyAccess::Allowed => None,
        KeyAccess::Protected => Some(format!(
            "`{key}` is protected: security-sensitive settings can only be changed by the user in Settings."
        )),
        KeyAccess::OtherChange(hint) => Some(format!("Change `{key}` with {hint}.")),
        KeyAccess::Unknown => Some(unknown_key(key)),
    }
}

/// The message for a key that is no setting, naming the closest setting keys (to the part
/// after a section id, if the key starts with one).
fn unknown_key(key: &str) -> String {
    let unprefixed = key
        .split_once('.')
        .filter(|(first, _)| SECTIONS.iter().any(|section| section.id == *first))
        .map_or(key, |(_, rest)| rest);
    let top = unprefixed.split('.').next().unwrap_or_default();
    let allowed = SECTIONS
        .iter()
        .flat_map(|section| section.keys.iter().copied());
    let suggestions = suggest::closest(top, allowed);
    let hint = match suggestions.as_slice() {
        [] => String::new(),
        names => {
            let quoted: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
            format!(" Did you mean {}?", quoted.join(" or "))
        }
    };
    format!(
        "`{key}` is not a setting agents can change.{hint} Setting keys are the names inside a get_settings section (`font_size`, not `font.font_size`); call get_settings to see them."
    )
}

/// Current value of setting `key`, or `None` when it is unknown or not readable by agents.
#[must_use]
pub fn setting_value(config: &AppConfig, key: &str) -> Option<Value> {
    let key = setting_key(key);
    if key_access(key) != KeyAccess::Allowed {
        return None;
    }
    let tree = serde_json::to_value(config).ok()?;
    get_path(&tree, key).cloned()
}

/// Settings of `section` (all sections when `None`) plus the listed `keys`, keyed by section
/// then setting. Protected and internal keys are never included.
///
/// # Errors
///
/// Returns a message for the agent naming the known sections when `section` is unknown.
pub fn read_settings(
    config: &AppConfig,
    section: Option<&str>,
    keys: &[String],
) -> Result<Value, String> {
    let tree = serde_json::to_value(config).map_err(|err| err.to_string())?;
    let sections: Vec<&SettingsSection> = match section {
        Some(id) => vec![
            SECTIONS
                .iter()
                .find(|known| known.id == id)
                .ok_or_else(|| unknown_section(id))?,
        ],
        None if keys.is_empty() => SECTIONS.iter().collect(),
        None => Vec::new(),
    };
    let mut out = Map::new();
    for known in sections {
        let mut values = Map::new();
        for key in known.keys {
            values.insert(
                (*key).to_owned(),
                tree.get(*key).cloned().unwrap_or(Value::Null),
            );
        }
        out.insert(known.id.to_owned(), Value::Object(values));
    }
    if !keys.is_empty() {
        let mut values = Map::new();
        for key in keys {
            let bare = setting_key(key);
            let value = if key_access(bare) == KeyAccess::Allowed {
                get_path(&tree, bare).cloned().unwrap_or(Value::Null)
            } else {
                Value::String(refusal(key).unwrap_or_default())
            };
            values.insert(key.clone(), value);
        }
        out.insert(String::from("keys"), Value::Object(values));
    }
    Ok(Value::Object(out))
}

fn unknown_section(id: &str) -> String {
    let known: Vec<&str> = SECTIONS.iter().map(|section| section.id).collect();
    format!("Unknown section `{id}`. Sections: {}.", known.join(", "))
}

/// `config` with setting `key` set to `value`, checked against the config types and ranges.
/// A leading section id is dropped first ([`setting_key`]).
///
/// # Errors
///
/// Returns a message for the agent when the key is protected, unknown, or the value does not
/// fit.
pub fn change_setting(config: &AppConfig, key: &str, value: &Value) -> Result<AppConfig, String> {
    if let Some(refused) = refusal(key) {
        return Err(refused);
    }
    let key = setting_key(key);
    let mut next = patch(config, key, value, AppConfig::clamp_values)
        .map_err(|reason| format!("Invalid value for `{key}`: {reason}"))?;
    // Not part of the JSON form; keep what was loaded.
    next.github_stars_hidden
        .clone_from(&config.github_stars_hidden);
    Ok(next)
}

#[cfg(test)]
mod tests;
