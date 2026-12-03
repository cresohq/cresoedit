//! Versioned `/api/v1` REST and WebSocket protocol types shared by the mobile PWA and any future
//! native companion apps.

mod archive;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_agents::{
    AgentPlan, AgentRunState, ChatMessage, ConfigOption, ModelInfo, PermissionRequest, PromptQueue,
    ProviderId, UsageSnapshot,
};
use serde::{Deserialize, Serialize};

pub use archive::{ArchiveRestoreReply, ArchivedChatSnapshot};

/// Protocol schema version exposed by `/api/v1`.
pub const API_VERSION: u32 = 1;

/// High-level runtime status of the local remote companion server.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RemoteServerStatus {
    /// Server is disabled and not listening on any socket.
    #[default]
    Stopped,
    /// Server is listening and accepting authenticated companion connections.
    Running {
        /// Actual bound socket address (e.g. `0.0.0.0:4789` or `127.0.0.1:4789`).
        bound_addr: String,
        /// Recommended browser/QR base URL (`public_url` if set, otherwise detected LAN/local URL).
        access_url: String,
        /// Number of currently active WebSocket clients.
        connected_clients: usize,
    },
    /// Server failed to start (e.g. port already bound by another process).
    Failed(String),
}

/// Summary of an installed/enabled provider profile offered when creating a new chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderOptionDto {
    /// Stable agent provider identifier.
    pub provider: ProviderId,
    /// Human-readable provider name.
    pub display_name: String,
    /// Whether the provider CLI is installed and available.
    pub installed: bool,
    /// Optional profiles available for this provider.
    pub profiles: Vec<ProfileOptionDto>,
    /// Default model ID configured for this provider, if known.
    pub default_model: Option<String>,
}

/// One selectable account profile for a provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileOptionDto {
    /// Stable profile identifier (`None` represents the default profile).
    pub id: Option<String>,
    /// Display label shown in the New Chat sheet.
    pub label: String,
}

/// Lightweight overview of one open CresoEdit workspace window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceOverviewDto {
    /// Stable identifier for this open workspace window (canonical path hash or window ID).
    pub id: String,
    /// Short project folder name (e.g. `cresoedit`).
    pub name: String,
    /// Full workspace root path on the host machine.
    pub path: String,
    /// Number of active (non-archived) chats in this workspace.
    pub active_chat_count: usize,
    /// Number of archived chats in this workspace.
    pub archived_chat_count: usize,
    /// Number of sessions currently connecting or streaming.
    pub working_count: usize,
    /// Number of sessions currently paused awaiting permission or plan approval.
    pub approval_count: usize,
    /// Number of sessions currently in an error state.
    pub error_count: usize,
    /// Current Git branch name, if the workspace is inside a Git repository.
    pub git_branch: Option<String>,
    /// Total count of uncommitted Git entries (staged + unstaged + untracked + conflicted).
    pub git_dirty_count: usize,
    /// Whether this project currently has an open desktop CresoEdit window.
    #[serde(default)]
    pub window_open: bool,
    /// Whether this project is pinned as always-available for Remote Companion.
    #[serde(default)]
    pub pinned: bool,
}

/// Computes a deterministic, stable workspace identifier for a project root path.
///
/// Uses an FNV-1a 64-bit hash over the canonicalized path (falling back to the raw path if the
/// directory does not currently exist on disk), so remote clients keep a stable ID across
/// window open/close cycles.
#[must_use]
pub fn workspace_id_for_path(path: &Path) -> String {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let hash = fnv1a_64(canonical.to_string_lossy().as_bytes());
    format!("ws-{hash:016x}")
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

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

/// Summary row for an active or archived chat inside a workspace.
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
    /// Active model ID, if selected.
    pub selected_model: Option<String>,
    /// Current lifecycle state (`idle` for archived chats).
    pub run_state: RemoteRunState,
    /// Whether this chat has a pending permission request.
    pub has_pending_permission: bool,
    /// Whether this chat has a pending plan approval request.
    pub has_pending_plan: bool,
    /// Whether this chat is archived.
    pub archived: bool,
    /// Number of messages currently in this chat.
    pub message_count: usize,
    /// Last update timestamp (UNIX seconds).
    pub updated_at_secs: u64,
    /// Last error string if `run_state == Error`.
    pub last_error: Option<String>,
}

/// A waiting prompt with its stable queue identifier and send state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedPromptDto {
    /// Queue identifier scoped to the chat.
    pub id: u64,
    /// Message text, possibly empty for an attachment-only prompt.
    pub text: String,
    /// Number of attachments stored with the message on the host.
    pub attachment_count: usize,
    /// Whether this message has been selected to send when the active turn stops.
    pub sending: bool,
}

impl QueuedPromptDto {
    /// Returns waiting prompts in FIFO order without copying attachment contents.
    #[must_use]
    pub fn from_queue(queue: &PromptQueue, send_now: Option<u64>) -> Vec<Self> {
        queue
            .iter()
            .map(|prompt| Self {
                id: prompt.id,
                text: prompt.text.clone(),
                attachment_count: prompt.attachments.len(),
                sending: send_now == Some(prompt.id),
            })
            .collect()
    }
}

/// Full detail payload for a single chat (active or archived).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatDetailDto {
    /// Summary metadata for this chat.
    pub summary: ChatSummaryDto,
    /// Ordered chat timeline messages shared by `Arc` to avoid deep-cloning large transcripts.
    pub messages: Vec<Arc<ChatMessage>>,
    /// Available models reported by the provider session.
    pub models: Vec<ModelInfo>,
    /// Dynamic runtime configuration options (model, effort, mode).
    pub config_options: Vec<ConfigOption>,
    /// Active blocking permission prompt, if any.
    pub pending_permission: Option<PermissionRequest>,
    /// Active blocking plan approval prompt, if any.
    pub pending_plan: Option<AgentPlan>,
    /// Queued user prompts waiting to dispatch when the active turn completes.
    pub queued_prompts: Vec<String>,
    /// Queued prompts with identifiers for actions from the companion.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue_items: Vec<QueuedPromptDto>,
    /// Queue item to preview in the timeline while the agent connects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connecting_prompt_id: Option<u64>,
    /// Token/quota usage snapshot.
    pub usage: UsageSnapshot,
}

/// Single file entry in the lightweight Git status overview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitFileDto {
    /// Repository-relative forward-slash path.
    pub path: String,
    /// Original path for renames/copies.
    pub original_path: Option<String>,
    /// Short single-letter status badge (`A`, `M`, `D`, `R`, `C`, `U`, `!`).
    pub badge: String,
    /// Whether the path is a Git submodule.
    pub is_submodule: bool,
}

/// Lightweight Git repository overview for a workspace (no diffs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Independent Git status flags serialized directly in /api/v1 JSON"
)]
pub struct GitOverviewDto {
    /// Whether the workspace is a Git repository.
    pub is_repo: bool,
    /// Current branch name or short detached OID.
    pub branch: String,
    /// Whether HEAD is detached.
    pub detached: bool,
    /// Optional upstream tracking branch.
    pub upstream: Option<String>,
    /// Commits ahead of upstream.
    pub ahead: u32,
    /// Commits behind upstream.
    pub behind: u32,
    /// Merge in progress.
    pub in_merge: bool,
    /// Rebase in progress.
    pub in_rebase: bool,
    /// Staged files.
    pub staged: Vec<GitFileDto>,
    /// Unstaged modified/deleted files.
    pub unstaged: Vec<GitFileDto>,
    /// Untracked files.
    pub untracked: Vec<GitFileDto>,
    /// Conflicted files.
    pub conflicted: Vec<GitFileDto>,
}

/// Internal snapshot of one open workspace maintained by the desktop bridge.
#[derive(Debug, Clone, Default)]
pub struct WorkspaceSnapshot {
    /// Overview metadata.
    pub overview: Option<WorkspaceOverviewDto>,
    /// Full workspace root path.
    pub root_path: PathBuf,
    /// Active chats keyed in display order.
    pub active_chats: Vec<ChatDetailDto>,
    /// Archived chat metadata in display order.
    pub archived_chats: Arc<Vec<ArchivedChatSnapshot>>,
    /// Lightweight Git status snapshot, if available.
    pub git: Option<GitOverviewDto>,
    /// Providers available for starting a new chat.
    pub providers: Vec<ProviderOptionDto>,
}

/// Response returned by `GET /api/v1/me`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeResponse {
    /// Protocol version (`1`).
    pub api_version: u32,
    /// Authenticated device ID.
    pub device_id: String,
    /// Authenticated device display label.
    pub device_label: String,
    /// Whether remote permission/plan approvals are permitted by host settings.
    pub allow_approvals: bool,
    /// Host machine display name.
    pub host_name: String,
}

/// Request payload for `POST /api/v1/pair`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairRequest {
    /// Short-lived one-time pairing code displayed in CresoEdit.
    pub code: String,
    /// Optional friendly device name (e.g. `"Pixel 9"`).
    pub device_label: Option<String>,
}

/// Response payload for `POST /api/v1/pair`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairResponse {
    /// Newly issued device ID.
    pub device_id: String,
    /// Stored device display label.
    pub device_label: String,
    /// Raw bearer token (primarily for native apps; browsers also receive an `HttpOnly` cookie).
    pub token: String,
}

/// Response payload for `GET /api/v1/workspaces/{id}/chats`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceChatsResponse {
    /// Workspace overview.
    pub workspace: WorkspaceOverviewDto,
    /// Active (non-archived) chat summaries.
    pub active: Vec<ChatSummaryDto>,
    /// Archived chat summaries.
    pub archived: Vec<ChatSummaryDto>,
    /// Available providers/profiles for creating a new chat.
    pub providers: Vec<ProviderOptionDto>,
}

/// Request payload for `POST /api/v1/workspaces/{id}/chats`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateChatRequest {
    /// Provider to launch.
    pub provider: ProviderId,
    /// Optional profile ID (`None` uses default/active profile).
    pub profile_id: Option<String>,
    /// Optional initial model ID.
    pub model_id: Option<String>,
    /// Optional initial prompt to send immediately after opening.
    pub initial_prompt: Option<String>,
}

/// Request payload for sending a prompt via REST or WebSocket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendPromptRequest {
    /// Prompt text.
    pub prompt: String,
}

/// Replaces the text of one queued prompt, preserving its queue position and attachments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditQueuedPromptRequest {
    /// Text shown when the companion opened the editor, used to detect intervening edits.
    pub original_text: String,
    /// Replacement text.
    pub text: String,
}

/// Reasons a queued edit can be rejected by the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueuedPromptEditError {
    /// The chat or its queued message is gone.
    Missing,
    /// Someone edited the message while the companion editor was open.
    Changed,
    /// The message is already being sent.
    Sending,
    /// The new text and the existing attachments are both empty.
    Empty,
}

/// A pending HTTP edit response carried with the corresponding desktop command.
#[derive(Debug, Clone)]
pub struct QueuedPromptEditReply(async_channel::Sender<Result<(), QueuedPromptEditError>>);

impl QueuedPromptEditReply {
    pub(crate) fn new() -> (
        Self,
        async_channel::Receiver<Result<(), QueuedPromptEditError>>,
    ) {
        let (sender, receiver) = async_channel::bounded(1);
        (Self(sender), receiver)
    }

    /// Applies an edit and returns its result to the waiting client, if still connected.
    pub fn respond_with(self, apply: impl FnOnce() -> Result<(), QueuedPromptEditError>) {
        if !self.0.is_closed() {
            let _ = self.0.try_send(apply());
        }
    }
}

impl PartialEq for QueuedPromptEditReply {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}

impl Eq for QueuedPromptEditReply {}

/// Request payload for changing a model or config option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetConfigOptionRequest {
    /// Config option identifier (e.g. `"model"`, `"reasoning_effort"`, `"mode"`).
    pub option_id: String,
    /// Selected option value.
    pub value: String,
}

/// Request payload for answering a permission request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RespondPermissionRequest {
    /// Correlation request ID.
    pub request_id: String,
    /// Chosen option ID (empty string denies/cancels).
    pub option_id: String,
}

/// Request payload for answering a plan approval request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RespondPlanRequest {
    /// Correlation request ID.
    pub request_id: String,
    /// Whether the plan was accepted.
    pub accepted: bool,
    /// Optional rejection reason.
    pub reason: Option<String>,
}

/// Events pushed from the server to connected WebSocket clients.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerEvent {
    /// Full workspace list changed (window opened/closed, badge counts updated).
    WorkspacesUpdated {
        /// Current list of open workspaces.
        workspaces: Vec<WorkspaceOverviewDto>,
    },
    /// A specific chat's live state or messages changed.
    ChatUpdated {
        /// Owning workspace ID.
        workspace_id: String,
        /// Updated full chat detail snapshot.
        chat: Box<ChatDetailDto>,
    },
    /// The list of active/archived chats or enabled providers in a workspace changed.
    WorkspaceChatsChanged {
        /// Owning workspace ID.
        workspace_id: String,
        /// Current active summaries.
        active: Vec<ChatSummaryDto>,
        /// Current archived summaries.
        archived: Vec<ChatSummaryDto>,
        /// Currently enabled providers & profiles for creating new chats.
        providers: Vec<ProviderOptionDto>,
    },
    /// Lightweight Git status changed for a workspace.
    GitUpdated {
        /// Owning workspace ID.
        workspace_id: String,
        /// Latest Git overview.
        git: GitOverviewDto,
    },
    /// High-priority notification hint for open PWA clients (approval needed / turn done / error).
    NotificationHint {
        /// Owning workspace ID.
        workspace_id: String,
        /// Workspace name.
        workspace_name: String,
        /// Chat ID.
        chat_id: String,
        /// Chat title.
        chat_title: String,
        /// Kind of alert (`"approval"`, `"turn_completed"`, `"error"`).
        kind: String,
        /// Short summary text.
        message: String,
    },
    /// Host setting change (e.g. `allow_approvals` toggled).
    HostSettingsUpdated {
        /// Whether remote approvals are permitted.
        allow_approvals: bool,
    },
    /// Command rejected or failed.
    CommandError {
        /// Human-readable error message.
        message: String,
    },
}

/// Commands sent from a WebSocket client to the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientWsCommand {
    /// Send a prompt to an active chat.
    SendPrompt {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Prompt text.
        prompt: String,
    },
    /// Cancel the running turn in an active chat.
    CancelTurn {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
    },
    /// Answer a pending permission prompt.
    RespondPermission {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Correlation request ID.
        request_id: String,
        /// Chosen option ID.
        option_id: String,
    },
    /// Answer a pending plan prompt.
    RespondPlan {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Correlation request ID.
        request_id: String,
        /// Whether accepted.
        accepted: bool,
        /// Optional rejection reason.
        reason: Option<String>,
    },
    /// Update a chat runtime option (model, reasoning effort, mode).
    SetConfigOption {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Option identifier.
        option_id: String,
        /// Selected value.
        value: String,
    },
    /// Create a new chat in the specified workspace.
    CreateChat {
        /// Target workspace ID.
        workspace_id: String,
        /// Provider to start.
        provider: ProviderId,
        /// Optional profile ID.
        profile_id: Option<String>,
        /// Optional model ID.
        model_id: Option<String>,
        /// Optional initial prompt.
        initial_prompt: Option<String>,
    },
    /// Restore an archived chat to active sessions.
    RestoreArchivedChat {
        /// Target workspace ID.
        workspace_id: String,
        /// Archived chat ID.
        chat_id: String,
    },
    /// Archive an active chat.
    ArchiveChat {
        /// Target workspace ID.
        workspace_id: String,
        /// Active chat ID.
        chat_id: String,
    },
    /// Request an immediate Git status refresh for a workspace.
    RefreshGit {
        /// Target workspace ID.
        workspace_id: String,
    },
}

/// Commands dispatched from `creso-remote` back into CresoEdit's desktop `AppState`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteCommand {
    /// Send a user prompt into the target workspace's chat.
    SendPrompt {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Prompt text.
        prompt: String,
    },
    /// Stops the active turn if needed and dispatches a selected queued prompt.
    SendQueuedPromptNow {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Stable queued prompt ID.
        prompt_id: u64,
        /// Whether the device may dismiss a pending plan to send the prompt.
        allow_plan_rejection: bool,
    },
    /// Edits one waiting prompt and reports the result to the companion.
    EditQueuedPrompt {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Stable queued prompt ID.
        prompt_id: u64,
        /// Original and replacement text.
        edit: EditQueuedPromptRequest,
        /// Pending HTTP response.
        reply: QueuedPromptEditReply,
    },
    /// Cancel the active turn in the target chat.
    CancelTurn {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
    },
    /// Respond to a pending permission request.
    RespondPermission {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Correlation request ID.
        request_id: String,
        /// Selected option ID.
        option_id: String,
    },
    /// Respond to a pending plan request.
    RespondPlan {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Correlation request ID.
        request_id: String,
        /// Accept or reject.
        accepted: bool,
        /// Optional rejection reason.
        reason: Option<String>,
    },
    /// Update a model or config option on the target chat.
    SetConfigOption {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Option ID.
        option_id: String,
        /// Selected value.
        value: String,
    },
    /// Spawn a new agent chat in the target workspace.
    CreateChat {
        /// Target workspace ID.
        workspace_id: String,
        /// Provider ID.
        provider: ProviderId,
        /// Optional profile ID.
        profile_id: Option<String>,
        /// Optional model ID.
        model_id: Option<String>,
        /// Optional initial prompt.
        initial_prompt: Option<String>,
    },
    /// Restore an archived chat in the target workspace.
    RestoreArchivedChat {
        /// Target workspace ID.
        workspace_id: String,
        /// Archived chat ID.
        chat_id: String,
        /// HTTP request waiting for the result, if any.
        reply: Option<ArchiveRestoreReply>,
    },
    /// Archive an active chat in the target workspace.
    ArchiveChat {
        /// Target workspace ID.
        workspace_id: String,
        /// Active chat ID.
        chat_id: String,
    },
    /// Refresh Git status for the target workspace.
    RefreshGit {
        /// Target workspace ID.
        workspace_id: String,
    },
}

/// Converts a `creso_git::RepoSummary` into a serializable lightweight [`GitOverviewDto`].
#[must_use]
pub fn git_overview_from_summary(summary: &creso_git::RepoSummary) -> GitOverviewDto {
    let map_entries = |entries: &[creso_git::StatusEntry]| -> Vec<GitFileDto> {
        entries
            .iter()
            .map(|entry| GitFileDto {
                path: entry.path.clone(),
                original_path: entry.original_path.clone(),
                badge: entry.kind.badge().to_owned(),
                is_submodule: entry.is_submodule,
            })
            .collect()
    };

    GitOverviewDto {
        is_repo: true,
        branch: summary.branch.clone(),
        detached: summary.detached,
        upstream: summary.upstream.clone(),
        ahead: summary.ahead,
        behind: summary.behind,
        in_merge: summary.in_merge,
        in_rebase: summary.in_rebase,
        staged: map_entries(&summary.staged),
        unstaged: map_entries(&summary.unstaged),
        untracked: map_entries(&summary.untracked),
        conflicted: map_entries(&summary.conflicted),
    }
}

/// Computes total dirty entry count for a [`GitOverviewDto`].
#[must_use]
pub const fn git_dirty_count(git: &GitOverviewDto) -> usize {
    git.staged.len() + git.unstaged.len() + git.untracked.len() + git.conflicted.len()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{WorkspaceOverviewDto, workspace_id_for_path};

    #[test]
    fn workspace_id_for_path_is_deterministic_and_distinct() {
        let a1 = workspace_id_for_path(Path::new("/tmp/creso-a"));
        let a2 = workspace_id_for_path(Path::new("/tmp/creso-a"));
        let b = workspace_id_for_path(Path::new("/tmp/creso-b"));

        assert_eq!(a1, a2);
        assert_ne!(a1, b);
        assert!(a1.starts_with("ws-"));
        assert_eq!(a1.len(), 3 + 16);
    }

    #[test]
    fn overview_deserializes_legacy_json_without_window_open_or_pinned()
    -> Result<(), Box<dyn std::error::Error>> {
        let raw = r#"{
            "id": "ws-0123456789abcdef",
            "name": "cresoedit",
            "path": "/tmp/cresoedit",
            "active_chat_count": 1,
            "archived_chat_count": 2,
            "working_count": 0,
            "approval_count": 0,
            "error_count": 0,
            "git_branch": "main",
            "git_dirty_count": 0
        }"#;
        let dto: WorkspaceOverviewDto = serde_json::from_str(raw)?;
        assert!(!dto.window_open);
        assert!(!dto.pinned);
        Ok(())
    }
}
