//! Hidden one-shot sessions: an AI commit message, an inline edit.

use creso_agents::ProviderId;
use serde::{Deserialize, Serialize};

use crate::words::ChatError;

/// What one hidden oneshot session asks for.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EphemeralRequest {
    pub provider: ProviderId,
    /// Model to use; `None` picks the provider's small fast model.
    pub model: Option<String>,
    /// Session title, for logs and debugging only (the session is never shown).
    pub title: String,
    pub prompt: String,
}

impl std::fmt::Debug for EphemeralRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EphemeralRequest")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

/// Why a hidden oneshot session ended without an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EphemeralFailure {
    /// The agent reported an error (not signed in, usage limit, failed start, …).
    Error(ChatError),
    /// The CLI exited before the turn finished.
    Exited,
}

impl EphemeralFailure {
    /// The reason for a delegating agent: in English, whatever the interface language.
    #[must_use]
    pub fn agent_text(&self) -> String {
        match self {
            Self::Error(error) => error.to_string(),
            Self::Exited => String::from("The subagent's CLI exited."),
        }
    }
}

/// The result of a hidden oneshot session: the agent's last reply (raw), or why it failed.
pub type EphemeralResult = Result<Option<String>, EphemeralFailure>;
