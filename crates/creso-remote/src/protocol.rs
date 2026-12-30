//! Versioned `/api/v1` REST and WebSocket types shared by the web app and native companion apps.

mod archive;
mod background;
mod chat_switch;
mod device;
mod dictation;
mod forward;
mod git;
mod host_theme;
mod mention;
mod new_chat;
mod prompt;
mod queue;
mod respond;
mod schedule;
mod setup;
mod status;
mod summary;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_agents::{
    AgentPlan, ApprovalMode, AttachedImage, ChatMessage, ConfigOption, ModelInfo,
    PermissionRequest, ProviderId, UsageSnapshot,
};
use creso_pilot::PilotThinking;
use serde::{Deserialize, Serialize};

use crate::live_call::LiveCaller;
use crate::read_aloud::ReadAloudCaller;
use crate::routines::{RoutineAction, RoutineReply};
use crate::usage::{AccountUsageReply, UsageLimitDto};

pub use archive::{ArchiveRestoreReply, ArchivedChatSnapshot};
pub use background::{
    BackgroundTaskDto, BackgroundTaskStateDto, BackgroundWakeupDto, StopBackgroundTaskRequest,
};
pub use chat_switch::{
    AccountOptionDto, AccountSwitch, ApiKeyChoiceDto, ChatSwitchOptionsDto, ChatSwitchReply,
    ProviderChoiceDto, SwitchChatAccountRequest, SwitchChatProviderRequest,
};
pub use device::{
    MeResponse, NotificationKeyResponse, NotificationsDto, PairRequest, PairResponse,
};
pub(crate) use dictation::DICTATION_BODY_LIMIT;
pub use dictation::{Dictation, DictationError, DictationReply, DictationResponse};
pub use forward::{AnswerJson, JsonAnswer};
pub use git::{GitFileDto, GitOverviewDto};
pub use host_theme::{HostThemeDto, ThemeListResponse, is_hex_color};
pub(crate) use mention::MAX_FILE_QUERY_BYTES;
pub use mention::{
    FileMatchDto, FileMatchesResponse, FileMention, FindFilesError, FindFilesReply, MentionError,
    PromptCommandDto, PromptCommandsDto, PromptCommandsReply, PromptMentions, PromptSkillDto,
    SkillMention,
};
pub use new_chat::{
    CreateChatRequest, ModelOptionDto, ProfileOptionDto, ProviderModelsDto, ProviderModelsReply,
    ProviderOptionDto, ThinkingOptionDto,
};
pub(crate) use prompt::{PROMPT_BODY_LIMIT, normalize_prompt_images};
pub use prompt::{SendPromptError, SendPromptReply, SendPromptRequest};
pub use queue::{
    EditQueuedPromptRequest, QueuedPromptDto, QueuedPromptEditError, QueuedPromptEditReply,
    ScheduledPromptDto,
};
pub use respond::{
    RespondPermissionRequest, RespondPlanRequest, RespondReply, SetConfigOptionRequest,
};
pub use schedule::{SchedulePromptError, SchedulePromptReply, SchedulePromptRequest};
pub use setup::{RespondSetupRequest, SetupChangeDto, SetupProposalDto};
pub use status::RemoteServerStatus;
pub use summary::{ChatSummaryDto, RemoteRunState, RenameChatRequest, SetChatMarkedRequest};

/// Protocol schema version exposed by `/api/v1`.
pub const API_VERSION: u32 = 1;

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
    /// Number of other chats in which only a proposal of setup changes waits for the user. Apart
    /// from `approval_count`, so that clients that cannot show one do not count it.
    #[serde(default, skip_serializing_if = "summary::is_zero")]
    pub setup_count: usize,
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
    let hash = creso_core::hash::fnv1a(canonical.to_string_lossy().as_bytes());
    format!("ws-{hash:016x}")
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
    /// The ID of the open request, a plan or a permission, that `POST …/plan` can reject with a
    /// reason for the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejection_reason_for: Option<String>,
    /// The changes of CresoEdit's setup the agent proposes, while they wait for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_setup: Option<Arc<SetupProposalDto>>,
    /// The proposal that was answered last, so that a phone that still showed it can say so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_answered: Option<String>,
    /// Queued user prompts waiting to dispatch when the active turn completes.
    pub queued_prompts: Vec<String>,
    /// Queued prompts with identifiers for actions from the companion.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue_items: Vec<QueuedPromptDto>,
    /// Planned prompts waiting for a wall-clock send time on the host.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scheduled_items: Vec<ScheduledPromptDto>,
    /// Queue item to preview in the timeline while the agent connects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connecting_prompt_id: Option<u64>,
    /// Whether the chat's CLI can take queued messages into the running turn now (Steer shows).
    #[serde(default)]
    pub offers_steering: bool,
    /// Whether a steer can go out right now (not while an approval or "Send now" is pending).
    #[serde(default)]
    pub can_steer: bool,
    /// Background tasks the agent still runs, in the order they started.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub background_tasks: Vec<BackgroundTaskDto>,
    /// Whether the chat's agent accepts images (`None` until the agent reports it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_images: Option<bool>,
    /// The workspace's approval mode behind a Claude chat's permission control (`None` for other
    /// chats and Full Auto chats).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval_mode: Option<ApprovalMode>,
    /// Accounts and providers the chat can switch to (`None` from older hosts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch: Option<ChatSwitchOptionsDto>,
    /// Token/quota usage snapshot.
    pub usage: UsageSnapshot,
    /// The account's limit windows from `usage`, ready to show.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub usage_limits: Vec<UsageLimitDto>,
}

/// Internal snapshot of one open workspace maintained by the desktop bridge.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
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
    /// Creso Pilot overview, when the Pilot was used in this workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pilot: Option<crate::pilot::PilotStatusDto>,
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
    /// Sent on connect and after the client fell behind: reload everything shown.
    Resync {
        /// Current list of open workspaces.
        workspaces: Vec<WorkspaceOverviewDto>,
        /// The server understands [`ClientWsCommand::WatchChat`].
        #[serde(default)]
        chat_deltas: bool,
    },
    /// Reply to [`ClientWsCommand::Ping`]; proves the socket is still alive.
    Pong,
    /// What changed in the chat this client follows ([`ClientWsCommand::WatchChat`]).
    ChatDelta {
        /// The client's number of the watch this update belongs to.
        watch: u64,
        /// Number of the update within the watch, for [`ClientWsCommand::ConfirmChat`].
        seq: u64,
        /// Patch to the chat detail the client has (format: `live/patch.rs`).
        patch: serde_json::Value,
    },
    /// A specific chat's live state or messages changed. Only for clients that connected without
    /// `chat_deltas`; the others follow their open chat with [`ServerEvent::ChatDelta`].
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
        /// Current archived summaries (absent: unchanged, only sent to `chat_deltas` clients).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        archived: Option<Vec<ChatSummaryDto>>,
        /// Currently enabled providers & profiles for creating new chats (absent: unchanged).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        providers: Option<Vec<ProviderOptionDto>>,
        /// Whether only `active` differs from the last event.
        #[serde(skip)]
        only_active_changed: bool,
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
    /// Creso Pilot state of a workspace changed (older clients ignore this event).
    PilotUpdated {
        /// Owning workspace ID.
        workspace_id: String,
        /// Current Pilot overview.
        pilot: Box<crate::pilot::PilotStatusDto>,
    },
    /// Routines of a workspace changed (`None` = Routines was turned off).
    RoutinesUpdated {
        /// Owning workspace ID.
        workspace_id: String,
        /// Current routines.
        routines: Option<Vec<crate::routines::RoutineDto>>,
    },
    /// Host setting change (e.g. `allow_approvals` toggled).
    HostSettingsUpdated {
        /// Whether remote approvals are permitted.
        allow_approvals: bool,
        /// Whether planning prompts for later is allowed.
        planned_messages: bool,
        /// Whether chat replies can be read aloud.
        read_aloud: bool,
        /// Whether files of the project can be picked for a message.
        #[serde(default)]
        file_mentions: bool,
    },
    /// The desktop switched to another color theme.
    HostThemeUpdated {
        /// Colors of the new theme.
        theme: HostThemeDto,
    },
    /// Command rejected or failed.
    CommandError {
        /// Human-readable error message.
        message: String,
    },
}

/// Commands sent from a WebSocket client to the server.
///
/// Only what the web app sends over the socket lives here. Everything else (prompts, approvals,
/// runtime options, creating and archiving chats) is a REST route under `/api/v1`, so each
/// command is implemented and secured once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientWsCommand {
    /// Liveness probe; answered with [`ServerEvent::Pong`].
    Ping,
    /// Request an immediate Git status refresh for a workspace.
    RefreshGit {
        /// Target workspace ID.
        workspace_id: String,
    },
    /// Start, pause, or stop Creso Pilot in the target workspace.
    PilotControl {
        /// Target workspace ID.
        workspace_id: String,
        /// What to do.
        action: crate::pilot::PilotControl,
    },
    /// Follow the chat the client has open, instead of the one followed before.
    WatchChat {
        /// Client-chosen number, repeated in every update.
        watch: u64,
        /// Owning workspace ID.
        workspace_id: String,
        /// Chat ID.
        chat_id: String,
        /// `live_base` of the chat detail the client loaded; without it the first update carries
        /// the whole chat.
        #[serde(default)]
        base: Option<String>,
    },
    /// The client has no chat open any more.
    UnwatchChat,
    /// The client applied an update. Without it the server stops sending after a few.
    ConfirmChat {
        /// `watch` of the update.
        watch: u64,
        /// `seq` of the update.
        seq: u64,
    },
}

/// Commands dispatched from `creso-remote` back into CresoEdit's desktop `AppState`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteCommand {
    /// Send a user prompt into the target workspace's chat.
    SendPrompt {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Prompt text, possibly empty when images are attached.
        prompt: String,
        /// Images validated and normalized off the UI thread (empty for text-only prompts).
        images: Vec<AttachedImage>,
        /// Files and skills the user picked, which the server has checked.
        #[serde(default)]
        mentions: PromptMentions,
        /// Pending HTTP response for prompts with images, files, or skills, so the phone can show a
        /// rejection.
        reply: Option<SendPromptReply>,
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
    /// Steers a selected queued prompt into the running turn without stopping it.
    SteerQueuedPrompt {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Stable queued prompt ID.
        prompt_id: u64,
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
    /// Removes one waiting prompt before it is sent and reports the result to the companion.
    RemoveQueuedPrompt {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Stable queued prompt ID.
        prompt_id: u64,
        /// Pending HTTP response.
        reply: QueuedPromptEditReply,
    },
    /// Sends a planned prompt immediately, preserving its attachments.
    SendScheduledPromptNow {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Stable scheduled prompt ID.
        prompt_id: u64,
    },
    /// Plans a prompt for later and reports the result to the companion.
    SchedulePrompt {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Text and send time.
        request: SchedulePromptRequest,
        /// Pending HTTP response.
        reply: SchedulePromptReply,
    },
    /// Removes one planned prompt from the host schedule list.
    RemoveScheduledPrompt {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Stable scheduled prompt ID.
        prompt_id: u64,
    },
    /// Ask the chat's agent to stop one of its background tasks.
    StopBackgroundTask {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Agent-assigned task ID.
        task_id: String,
    },
    /// Cancel the wake-up the chat's agent scheduled for itself.
    CancelWakeup {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
    },
    /// Cancel a pending automatic `continue` scheduled after a usage limit reset.
    CancelUsageLimitContinue {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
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
        /// Says whether the request was still open. `None` when nobody waits for it.
        reply: Option<RespondReply>,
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
        /// What should be different, for the agent. Only for a request that
        /// [`ChatDetailDto::rejection_reason_for`] names.
        reason: Option<String>,
        /// Says whether the plan was still open. `None` when nobody waits for it.
        reply: Option<RespondReply>,
    },
    /// Answer the setup changes an agent proposes.
    RespondSetup {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Which proposal, and what to apply.
        answer: RespondSetupRequest,
        /// Says whether the proposal was still open. `None` when nobody waits for it.
        reply: Option<RespondReply>,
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
    /// Continue a chat on another account, or on the stored API key or the account's sign-in.
    SwitchChatAccount {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// The requested change.
        switch: AccountSwitch,
        /// Pending HTTP response.
        reply: ChatSwitchReply,
    },
    /// Continue a chat with another provider (fresh session, history goes with the next prompt).
    SwitchChatProvider {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Provider to switch to.
        provider: ProviderId,
        /// Pending HTTP response.
        reply: ChatSwitchReply,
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
        /// Optional starting thinking level.
        thinking: Option<PilotThinking>,
    },
    /// Report the provider's models and thinking levels (fetched on first use).
    ListProviderModels {
        /// Target workspace ID.
        workspace_id: String,
        /// Provider whose lists are wanted.
        provider: ProviderId,
        /// Pending HTTP response.
        reply: ProviderModelsReply,
    },
    /// Report the commands and skills a message to the chat can use.
    ListPromptCommands {
        /// Target workspace ID.
        workspace_id: String,
        /// Target chat ID.
        chat_id: String,
        /// Pending HTTP response.
        reply: PromptCommandsReply,
    },
    /// Find files and folders of the target workspace. Only an editor that shows it can.
    #[serde(skip)]
    FindFiles {
        /// Target workspace ID.
        workspace_id: String,
        /// What the user typed.
        query: String,
        /// Pending HTTP response.
        reply: FindFilesReply,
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
    /// Mark an active chat to come back to it, or clear its mark.
    SetChatMarked {
        /// Target workspace ID.
        workspace_id: String,
        /// Active chat ID.
        chat_id: String,
        /// The wanted state.
        marked: bool,
    },
    /// Give an active chat a title of the user's choice, which no automatic one replaces.
    RenameChat {
        /// Target workspace ID.
        workspace_id: String,
        /// Active chat ID.
        chat_id: String,
        /// The new title; a longer one than a chat can have is cut.
        title: String,
    },
    /// Refresh Git status for the target workspace.
    RefreshGit {
        /// Target workspace ID.
        workspace_id: String,
    },
    /// Start, pause, or stop Creso Pilot in the target workspace.
    PilotControl {
        /// Target workspace ID.
        workspace_id: String,
        /// What to do.
        action: crate::pilot::PilotControl,
    },
    /// Read, change, or run a routine of the target workspace.
    #[serde(skip)]
    Routine {
        /// Target workspace ID.
        workspace_id: String,
        /// What to do.
        action: RoutineAction,
        /// Pending HTTP response.
        reply: RoutineReply,
    },
    /// Report the usage limits of every agent account and read stale ones (no workspace).
    ReadAccountUsage {
        /// Read again although the known values are recent.
        force: bool,
        /// Pending HTTP response.
        reply: AccountUsageReply,
    },
    /// Another computer that runs `CresoEdit` connected (not tied to a workspace).
    #[serde(skip)]
    OpenComputer(crate::ComputerCaller),
    /// Start or resume a Live call (not tied to a workspace).
    #[serde(skip)]
    OpenLiveCall(LiveCaller),
    /// Read a reply aloud to a phone (not tied to a workspace).
    #[serde(skip)]
    ReadAloud(ReadAloudCaller),
    /// Write down what a phone recorded (not tied to a workspace).
    #[serde(skip)]
    Dictate {
        /// Load the model, or the sound.
        what: Dictation,
        /// Pending HTTP response.
        reply: DictationReply,
    },
}

#[cfg(test)]
mod tests;
