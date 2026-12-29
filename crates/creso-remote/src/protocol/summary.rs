//! The summary row of a chat in the Companion's lists, and the requests that mark or rename one.

use creso_agents::{AgentRunState, ProviderId};
use serde::{Deserialize, Serialize};

use super::BackgroundWakeupDto;

/// Lifecycle state serialized over `/api/v1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteRunState {
    /// Ready for the next prompt.
    #[default]
    Idle,
    /// Starting process / protocol handshake.
    Connecting,
    /// Actively streaming output, thoughts, or tool calls.
    Working,
    /// Paused awaiting explicit user permission or plan decision.
    WaitingForApproval,
    /// Last turn errored or process exited unexpectedly.
    Error,
}

impl From<AgentRunState> for RemoteRunState {
    fn from(value: AgentRunState) -> Self {
        match value {
            AgentRunState::Idle => Self::Idle,
            AgentRunState::Connecting => Self::Connecting,
            AgentRunState::Working => Self::Working,
            AgentRunState::WaitingForApproval => Self::WaitingForApproval,
            AgentRunState::Error => Self::Error,
        }
    }
}

/// Body of `POST …/chats/{chat_id}/mark`. The value is explicit, so a repeated request is harmless.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetChatMarkedRequest {
    /// Whether the chat should be marked.
    pub marked: bool,
}

/// Body of `POST …/chats/{chat_id}/title`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameChatRequest {
    /// The new title. It must not be blank.
    pub title: String,
}

/// Summary row for an active or archived chat inside a workspace.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of a chat, not a packed mode enum"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSummaryDto {
    /// Stable CresoEdit chat identifier (`StoredChat::id`).
    pub chat_id: String,
    /// Owning workspace ID.
    pub workspace_id: String,
    /// Provider owning this conversation.
    pub provider: ProviderId,
    /// Display label of the provider.
    pub provider_label: String,
    /// Account profile label.
    pub profile_label: String,
    /// Human-readable chat title.
    pub title: String,
    /// Whether the user marked this chat to come back to it. Always sent, so the page knows that
    /// this host supports marks.
    #[serde(default)]
    pub marked: bool,
    /// Active model ID, if selected.
    pub selected_model: Option<String>,
    /// Current lifecycle state (`idle` for archived chats).
    pub run_state: RemoteRunState,
    /// Whether this chat has a pending permission request.
    pub has_pending_permission: bool,
    /// Whether this chat has a pending plan approval request.
    pub has_pending_plan: bool,
    /// Whether setup changes the agent proposes wait for the user.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_pending_setup: bool,
    /// Whether this chat is archived.
    pub archived: bool,
    /// Number of messages currently in this chat.
    pub message_count: usize,
    /// Last update timestamp (UNIX seconds).
    pub updated_at_secs: u64,
    /// Last error string if `run_state == Error`.
    pub last_error: Option<String>,
    /// Number of background tasks and subagents the agent still runs (`0` when none or for older hosts).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub background_task_count: usize,
    /// Wake-up the agent scheduled for itself, while it is pending.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_wakeup: Option<BackgroundWakeupDto>,
    /// Unix timestamp (seconds) when the host will send `continue` after a usage limit resets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_limit_continue_at_secs: Option<u64>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes the field by reference"
)]
pub(super) const fn is_zero(count: &usize) -> bool {
    *count == 0
}
