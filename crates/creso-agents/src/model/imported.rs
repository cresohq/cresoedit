//! Origin metadata for chats imported from external coding tools.

use serde::{Deserialize, Serialize};

use super::ProviderId;

/// External coding tool from which projects and chats can be imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalTool {
    ClaudeCode,
    Codex,
    Antigravity,
}

impl ExternalTool {
    /// All supported external tools in display order.
    pub const ALL: &'static [Self] = &[Self::ClaudeCode, Self::Codex, Self::Antigravity];

    /// Human-readable product name of the external tool.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
        }
    }

    /// Stable storage key.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude_code",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
        }
    }

    /// CresoEdit provider corresponding to this external tool.
    #[must_use]
    pub const fn provider(self) -> ProviderId {
        match self {
            Self::ClaudeCode => ProviderId::Claude,
            Self::Codex => ProviderId::Codex,
            Self::Antigravity => ProviderId::Antigravity,
        }
    }
}

/// Origin recorded on a chat imported from another tool, used for display and deduplication.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ImportedFrom {
    /// Tool the chat was imported from.
    pub tool: ExternalTool,
    /// Stable conversation or session identifier inside that tool.
    pub session_id: String,
}
