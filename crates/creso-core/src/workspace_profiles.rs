//! Workspace Profiles: named, reusable workspace setups (`workspace-profiles.toml`).
//!
//! A profile holds what a person sets up for one kind of work: the panel layout, theme, editor
//! font, shortcuts, the terminal panel, and which agents run commit messages and inline edits.
//! It never holds credentials (Git identities, agent accounts, environment variables, tokens) or
//! live process state (terminal sessions, agent chats): those are not fields of
//! [`ProfileSettings`], so they cannot be captured.
//!
//! Profiles are global and can be assigned per project. A profile is a snapshot: applying it
//! copies its values into the window's config, and later changes in that window never touch the
//! profile until it is updated explicitly ([`WorkspaceProfiles::update`]).
//!
//! Every field is optional so a profile written by an older version (without a newer field) or a
//! value this version cannot read leaves that part of the current setup as it is.

mod store;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

pub use store::{
    MAX_PROFILE_NAME_CHARS, PROFILES_FILE_NAME, PROFILES_SCHEMA_VERSION, ProfileError,
    WorkspaceProfile, WorkspaceProfiles,
};

use crate::config::{AppConfig, KeyOverrides, KeymapPreset, SidebarPosition};

/// The setup a profile restores. `None` leaves that part of the current setup unchanged.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileSettings {
    /// Whether the sidebar is shown.
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub sidebar_visible: Option<bool>,
    /// Which side the sidebar is docked to (the agent dock takes the other side).
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub sidebar_position: Option<SidebarPosition>,
    /// Sidebar width in logical pixels.
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub sidebar_width: Option<f32>,
    /// Whether the AI Agent Dock is shown.
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent_dock_visible: Option<bool>,
    /// AI Agent Dock width in logical pixels.
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent_dock_width: Option<f32>,
    /// Whether the terminal panel is open. Opening it starts a shell only when it has none;
    /// closing it only hides it, running terminals keep going.
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub terminal_open: Option<bool>,
    /// Terminal panel height in logical pixels.
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub terminal_height: Option<f32>,
    /// Color theme id.
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub theme_id: Option<String>,
    /// Editor font family.
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub editor_font_family: Option<String>,
    /// Editor font size in logical pixels.
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub font_size: Option<f32>,
    /// Default keys the shortcuts start from.
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub keymap_preset: Option<KeymapPreset>,
    /// Customized shortcuts (`action_id -> keys`), replacing the current ones as a whole.
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub keybindings: Option<KeyOverrides>,
    /// Agent provider id for AI commit messages (empty: auto-pick).
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub commit_message_agent: Option<String>,
    /// Agent provider id for Edit with Agent (empty: auto-pick).
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub inline_edit_agent: Option<String>,
    /// Model id for Edit with Agent (empty: the provider's small fast model).
    #[serde(
        deserialize_with = "deserialize_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub inline_edit_model: Option<String>,
}

/// What applying a profile could not restore.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ApplyReport {
    /// The profile's theme is not installed; the current theme was kept.
    pub missing_theme: Option<String>,
}

impl ProfileSettings {
    /// Captures the current setup of a window: its `config` and whether its terminal panel is
    /// open.
    #[must_use]
    pub fn capture(config: &AppConfig, terminal_open: bool) -> Self {
        Self {
            sidebar_visible: Some(config.sidebar_visible),
            sidebar_position: Some(config.sidebar_position),
            sidebar_width: Some(config.sidebar_width),
            agent_dock_visible: Some(config.agent_dock_visible),
            agent_dock_width: Some(config.agent_dock_width),
            terminal_open: Some(terminal_open),
            terminal_height: Some(config.terminal_height),
            theme_id: Some(config.theme_id.clone()),
            editor_font_family: Some(config.editor_font_family.clone()),
            font_size: Some(config.font_size),
            keymap_preset: Some(config.keymap_preset),
            keybindings: Some(config.keybindings.clone()),
            commit_message_agent: Some(config.commit_message_agent.clone()),
            inline_edit_agent: Some(config.inline_edit_agent.clone()),
            inline_edit_model: Some(config.inline_edit_model.clone()),
        }
    }

    /// Copies the profile's values into `config`, clamping sizes to their allowed ranges.
    ///
    /// `theme_is_dark` looks a theme up: `Some(dark)` for an installed theme, `None` for one that
    /// is not installed, which keeps the current theme. The terminal panel is not part of the
    /// config; the caller opens or hides it from [`Self::terminal_open`].
    pub fn apply_to(
        &self,
        config: &mut AppConfig,
        theme_is_dark: impl Fn(&str) -> Option<bool>,
    ) -> ApplyReport {
        let mut report = ApplyReport::default();
        if let Some(visible) = self.sidebar_visible {
            config.sidebar_visible = visible;
        }
        if let Some(position) = self.sidebar_position {
            config.sidebar_position = position;
        }
        if let Some(width) = self.sidebar_width {
            config.set_sidebar_width(width);
        }
        if let Some(visible) = self.agent_dock_visible {
            config.agent_dock_visible = visible;
        }
        if let Some(width) = self.agent_dock_width {
            config.set_agent_dock_width(width);
        }
        if let Some(height) = self.terminal_height {
            config.set_terminal_height(height);
        }
        // The current theme needs no lookup (user themes may still be loading at launch).
        if let Some(theme) =
            (self.theme_id.as_deref()).filter(|id| !id.is_empty() && *id != config.theme_id)
        {
            match theme_is_dark(theme) {
                Some(true) => theme.clone_into(&mut config.last_dark_theme),
                Some(false) => theme.clone_into(&mut config.last_light_theme),
                None => report.missing_theme = Some(theme.to_owned()),
            }
            if report.missing_theme.is_none() {
                theme.clone_into(&mut config.theme_id);
            }
        }
        if let Some(family) = self.editor_font_family.as_deref().map(str::trim)
            && !family.is_empty()
        {
            family.clone_into(&mut config.editor_font_family);
        }
        if let Some(size) = self.font_size.filter(|size| size.is_finite()) {
            config.font_size = size.clamp(crate::MIN_FONT_SIZE, crate::MAX_FONT_SIZE);
        }
        if let Some(preset) = self.keymap_preset {
            config.keymap_preset = preset;
        }
        if let Some(keys) = &self.keybindings {
            config.keybindings.clone_from(keys);
        }
        if let Some(agent) = &self.commit_message_agent {
            config.commit_message_agent.clone_from(agent);
        }
        if let Some(agent) = &self.inline_edit_agent {
            config.inline_edit_agent.clone_from(agent);
        }
        if let Some(model) = &self.inline_edit_model {
            config.inline_edit_model.clone_from(model);
        }
        report
    }
}

/// Reads a value, falling back to its default (and logging) when this version cannot read it,
/// so one unknown value never costs the rest of the profile.
fn deserialize_lenient<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = toml::Value::deserialize(deserializer)?;
    Ok(value.try_into().unwrap_or_else(|err| {
        tracing::warn!(%err, "Ignoring an unreadable workspace profile value");
        T::default()
    }))
}

#[cfg(test)]
mod tests;
