use creso_core::ai_workspace::AiWorkspaceSettings;
use creso_core::{AppConfig, SidebarPosition, prompt_skills::PromptSkills};

/// Preferences used to draw the panel, including the per-window text scale.
#[derive(Debug, PartialEq)]
pub(super) struct AgentPanelConfig {
    pub(super) prompt_skills: PromptSkills,
    pub(super) planned_messages_enabled: bool,
    /// Areas and chat width of the fullscreen AI workspace.
    pub(super) areas: AiWorkspaceSettings,
    /// Whether the Routines entry shows in the fullscreen rail.
    pub(super) routines: RoutinesEntry,
    pub(super) file_mentions: FileMentions,
    /// Whether the empty message box suggests the next message after a finished agent turn.
    pub(super) prompt_suggestions: PromptSuggestions,
    /// Whether message headers show the time each message was sent.
    pub(super) message_times: MessageTimes,
    pub(super) speech_model: String,
    pub(super) read_aloud: ReadAloudButton,
    pub(super) input_font_size: f32,
    pub(super) dock_side: SidebarPosition,
    /// Fullscreen chat sidebar is collapsed to a hover-to-peek edge.
    pub(super) rail_collapsed: bool,
    pub(super) rail_width: f32,
    /// Archive times use a 12-hour clock (resolved from the clock setting or the OS).
    pub(super) twelve_hour_clock: bool,
    /// Chat title characters shown in chat tab tooltips.
    pub(super) tooltip_title_chars: usize,
    pub(super) chat_tabs: ChatTabsLayout,
    pub(super) undo_changes: UndoChanges,
    pub(super) delegation: DelegationSwitch,
    /// Whether new chats may show a tip (the Tips in new chats setting).
    pub(super) chat_tips: ChatTips,
}

/// Whether the empty message box suggests the next message after a finished turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PromptSuggestions {
    Shown,
    Hidden,
}

impl PromptSuggestions {
    pub(super) const fn is_shown(self) -> bool {
        matches!(self, Self::Shown)
    }
}

/// Whether new chats may show a tip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChatTips {
    Shown,
    Hidden,
}

impl ChatTips {
    pub(super) const fn is_shown(self) -> bool {
        matches!(self, Self::Shown)
    }
}

/// Whether chats show their delegation switch (delegation is turned on in Settings), with the
/// settings it checks for allowed agents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum DelegationSwitch {
    Shown(Box<creso_core::agent_delegation::AgentDelegationSettings>),
    Hidden,
}

impl DelegationSwitch {
    /// The delegation settings while the switch shows.
    pub(super) fn settings(
        &self,
    ) -> Option<&creso_core::agent_delegation::AgentDelegationSettings> {
        match self {
            Self::Shown(settings) => Some(settings),
            Self::Hidden => None,
        }
    }
}

/// Whether **Undo changes** on an agent message can work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UndoChanges {
    Available,
    /// Local History is turned off, so nothing is recorded to undo.
    HistoryOff,
}

/// Whether message headers show when each message was sent (the Message times setting).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MessageTimes {
    Shown,
    Hidden,
}

impl MessageTimes {
    pub(super) const fn is_shown(self) -> bool {
        matches!(self, Self::Shown)
    }
}

/// What the speaker does when the reply is not already playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadAloudButton {
    SetUp,
    Play,
}

/// Whether the fullscreen rail lists Routines (the Routines setting).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RoutinesEntry {
    Shown,
    Hidden,
}

impl RoutinesEntry {
    pub(super) const fn is_shown(self) -> bool {
        matches!(self, Self::Shown)
    }
}

/// What typing `@` in the composer does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FileMentions {
    /// Opens the menu of project files and folders.
    Menu,
    /// Stays plain text (the setting is off).
    PlainText,
}

impl FileMentions {
    pub(super) const fn opens_menu(self) -> bool {
        matches!(self, Self::Menu)
    }
}

/// How the AI Agent Dock lays out its chat tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChatTabsLayout {
    /// All tabs, wrapped onto as many lines as they need.
    Expanded,
    /// One row that scrolls sideways.
    Compact,
}

impl ChatTabsLayout {
    pub(super) const fn is_compact(self) -> bool {
        matches!(self, Self::Compact)
    }
}

impl From<&AppConfig> for AgentPanelConfig {
    fn from(config: &AppConfig) -> Self {
        Self {
            prompt_skills: config.prompt_skills.clone(),
            planned_messages_enabled: config.planned_messages_enabled,
            areas: config.ai_workspace,
            routines: if config.routines_enabled {
                RoutinesEntry::Shown
            } else {
                RoutinesEntry::Hidden
            },
            file_mentions: if config.agent_file_mentions {
                FileMentions::Menu
            } else {
                FileMentions::PlainText
            },
            prompt_suggestions: if config.agent_prompt_suggestions {
                PromptSuggestions::Shown
            } else {
                PromptSuggestions::Hidden
            },
            message_times: if config.agent_message_times {
                MessageTimes::Shown
            } else {
                MessageTimes::Hidden
            },
            speech_model: config.speech_model.clone(),
            read_aloud: if config.read_aloud {
                ReadAloudButton::Play
            } else {
                ReadAloudButton::SetUp
            },
            input_font_size: config.agent_input_font_size * config.ui_scale,
            dock_side: config.agent_dock_position(),
            rail_collapsed: config.agent_rail_collapsed,
            rail_width: config.agent_rail_width,
            twelve_hour_clock: creso_ui_shared::clock_format::is_12_hour(config.clock_format),
            tooltip_title_chars: config.agent_tooltip_title_chars,
            chat_tabs: if config.agent_chat_tabs_compact {
                ChatTabsLayout::Compact
            } else {
                ChatTabsLayout::Expanded
            },
            undo_changes: if config.local_history.enabled {
                UndoChanges::Available
            } else {
                UndoChanges::HistoryOff
            },
            delegation: if config.agent_delegation.enabled {
                DelegationSwitch::Shown(Box::new(config.agent_delegation.clone()))
            } else {
                DelegationSwitch::Hidden
            },
            chat_tips: if config.agent_chat_tips {
                ChatTips::Shown
            } else {
                ChatTips::Hidden
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_window_preferences_and_ignores_editor_only_changes() {
        let mut config = AppConfig::default();
        let initial = AgentPanelConfig::from(&config);
        config.sidebar_visible = !config.sidebar_visible;
        assert_eq!(AgentPanelConfig::from(&config), initial);
        config.sidebar_position = config.sidebar_position.opposite();
        config.ui_scale = 1.5;
        let next = AgentPanelConfig::from(&config);
        assert_ne!(next, initial);
        assert_eq!(next.dock_side, config.sidebar_position.opposite());
        assert_eq!(next.input_font_size, config.agent_input_font_size * 1.5);
        config.agent_chat_tabs_compact = true;
        assert_eq!(
            AgentPanelConfig::from(&config).chat_tabs,
            ChatTabsLayout::Compact
        );
        assert!(AgentPanelConfig::from(&config).routines.is_shown());
        config.routines_enabled = false;
        assert!(!AgentPanelConfig::from(&config).routines.is_shown());
        config.agent_file_mentions = false;
        assert!(!AgentPanelConfig::from(&config).file_mentions.opens_menu());
        assert!(
            !AgentPanelConfig::from(&config)
                .prompt_suggestions
                .is_shown()
        );
        config.agent_prompt_suggestions = true;
        assert!(
            AgentPanelConfig::from(&config)
                .prompt_suggestions
                .is_shown()
        );
        assert!(AgentPanelConfig::from(&config).message_times.is_shown());
        config.agent_message_times = false;
        assert!(!AgentPanelConfig::from(&config).message_times.is_shown());
        assert_eq!(
            AgentPanelConfig::from(&config).read_aloud,
            ReadAloudButton::SetUp
        );
        config.read_aloud = true;
        assert_eq!(
            AgentPanelConfig::from(&config).read_aloud,
            ReadAloudButton::Play
        );
        config.local_history.enabled = false;
        assert_eq!(
            AgentPanelConfig::from(&config).undo_changes,
            UndoChanges::HistoryOff
        );
        assert!(
            AgentPanelConfig::from(&config)
                .delegation
                .settings()
                .is_none()
        );
        config.agent_delegation.enabled = true;
        // Shown without allowed agents too: it then says that none are set up.
        assert!(
            AgentPanelConfig::from(&config)
                .delegation
                .settings()
                .is_some()
        );
        config
            .agent_delegation
            .add_target(creso_core::agent_delegation::DelegationTarget::new(
                "cursor", None,
            ));
        assert!(
            AgentPanelConfig::from(&config)
                .delegation
                .settings()
                .is_some()
        );
        assert!(AgentPanelConfig::from(&config).chat_tips.is_shown());
        config.agent_chat_tips = false;
        assert!(!AgentPanelConfig::from(&config).chat_tips.is_shown());
    }
}
