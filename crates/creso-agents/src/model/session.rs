use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::ProviderId;

/// Summary of a persisted conversation/thread reported by a provider CLI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSummary {
    /// Native provider session / thread ID used to resume the chat.
    pub session_id: String,
    /// Provider owning this session.
    pub provider: ProviderId,
    /// Account profile ID under which this session was discovered.
    pub profile_id: Option<String>,
    /// Human-readable title or preview snippet.
    pub title: String,
    /// Project working directory associated with the session, if known.
    pub cwd: Option<PathBuf>,
    /// Last updated timestamp (ISO-8601 or formatted string from the CLI).
    pub updated_at: Option<String>,
}

/// Live lifecycle status of an open agent tab/session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentRunState {
    /// Ready for the next prompt.
    #[default]
    Idle,
    /// Spawning process and performing protocol handshake.
    Connecting,
    /// Streaming response, thoughts, or tool calls.
    Working,
    /// Paused awaiting user approval on a [`PermissionRequest`](super::PermissionRequest).
    WaitingForApproval,
    /// Last operation encountered an error or process exited abnormally.
    Error,
}

impl AgentRunState {
    /// Returns `true` while the session is connecting, actively running a turn, or waiting for approval.
    pub const fn is_busy(self) -> bool {
        matches!(
            self,
            Self::Connecting | Self::Working | Self::WaitingForApproval
        )
    }
}

#[cfg(test)]
mod tests {
    use super::AgentRunState;

    #[test]
    fn only_active_run_states_are_busy() {
        assert!(!AgentRunState::Idle.is_busy());
        assert!(!AgentRunState::Error.is_busy());
        assert!(AgentRunState::Connecting.is_busy());
        assert!(AgentRunState::Working.is_busy());
        assert!(AgentRunState::WaitingForApproval.is_busy());
    }
}
