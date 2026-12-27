//! Settings of the full-window AI workspace: which areas its chat sidebar offers and how wide
//! chats get.

use serde::{Deserialize, Serialize};

/// How wide a chat gets in the AI workspace. The chat dock always uses its whole width.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatWidth {
    /// A narrow column.
    Narrow,
    /// A column of comfortable line length.
    #[default]
    Normal,
    /// A wide column, for tables and long code lines.
    Wide,
    /// The whole space beside the chat sidebar.
    Full,
}

impl ChatWidth {
    /// The widest the chat column gets, in rems, so it follows the interface zoom; `None` for
    /// the whole width.
    #[must_use]
    pub const fn max_rems(self) -> Option<f32> {
        match self {
            Self::Narrow => Some(42.0),
            Self::Normal => Some(54.0),
            Self::Wide => Some(76.0),
            Self::Full => None,
        }
    }
}

/// AI workspace settings (`ai_workspace` in `config.toml`).
///
/// An area that is off is gone from the app: no entry, no command, no work in the background.
/// Routines have their own, older setting
/// (`routines_enabled`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each switch is one setting the user turns on or off"
)]
pub struct AiWorkspaceSettings {
    /// How wide chats get.
    pub chat_width: ChatWidth,
    /// Whether the open chats show as tabs above the chat while the chat sidebar is collapsed.
    pub chat_tabs: bool,
    /// Whether GitHub pull requests are on.
    pub pull_requests: bool,
    /// Whether GitHub Actions are on.
    pub actions: bool,
    /// Whether Creso Pilot is on.
    pub pilot: bool,
}

impl Default for AiWorkspaceSettings {
    fn default() -> Self {
        Self {
            chat_width: ChatWidth::default(),
            chat_tabs: true,
            pull_requests: true,
            actions: true,
            pilot: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::{AiWorkspaceSettings, ChatWidth};
    use crate::AppConfig;

    #[test]
    fn every_area_is_on_by_default_and_the_choices_round_trip() -> Result<(), Box<dyn Error>> {
        let missing: AppConfig = toml::from_str("")?;
        assert_eq!(missing.ai_workspace, AiWorkspaceSettings::default());
        assert!(missing.ai_workspace.pilot && missing.ai_workspace.pull_requests);

        let config = AppConfig {
            ai_workspace: AiWorkspaceSettings {
                chat_width: ChatWidth::Full,
                chat_tabs: false,
                pull_requests: false,
                actions: false,
                pilot: false,
            },
            ..AppConfig::default()
        };
        let loaded: AppConfig = toml::from_str(&config.render_toml()?)?;
        assert_eq!(loaded.ai_workspace, config.ai_workspace);
        Ok(())
    }

    #[test]
    fn a_single_key_keeps_the_other_defaults() -> Result<(), Box<dyn Error>> {
        let config: AppConfig = toml::from_str("[ai_workspace]\npilot = false")?;
        assert!(!config.ai_workspace.pilot);
        assert!(config.ai_workspace.actions);
        assert_eq!(config.ai_workspace.chat_width, ChatWidth::Normal);
        Ok(())
    }

    #[test]
    fn widths_grow_up_to_the_whole_space() {
        let widths = [ChatWidth::Narrow, ChatWidth::Normal, ChatWidth::Wide]
            .map(|width| width.max_rems().unwrap_or(f32::MAX));
        assert!(widths.is_sorted());
        assert_eq!(ChatWidth::Full.max_rems(), None);
    }
}
