//! Pure-Rust remote companion server for CresoEdit.
//!
//! Exposes a versioned `/api/v1` REST + WebSocket API for the phone app, so users can monitor active agent chats, approve permissions/plans, switch models,
//! start new chats, inspect archives, and view uncommitted Git files from a phone over their local
//! network or an optional HTTPS reverse proxy (e.g. nginx or Tailscale Serve).

mod auth;
mod computer;
mod error;
mod firewall;
mod git_dto;
mod handover;
mod host_name;
mod live;
mod live_call;
mod page;
mod pilot;
mod protocol;
mod push;
mod qr;
mod read_aloud;
mod relay;
mod reply;
mod routines;
mod server;
mod smart;
mod state;
#[cfg(test)]
mod test_support;
mod usage;
mod ws;

pub use auth::{
    ActivePairing, AuthManager, AuthenticatedDevice, ClientIdentity, ConnectError, DeviceKind,
    Introducer, NewTicket, Newcomer, PAIRING_CODE_TTL, PairFailure, PairedDeviceInfo, computer_id,
    is_scan_newer,
};
pub use computer::{
    COMPUTER_ROUTE, ComputerCaller, MOST_COMPUTER_BYTES, MOST_PART_BYTES, MessageParts, PartError,
    message_parts,
};
pub use error::RemoteError;
pub use firewall::{
    FirewallPortStatus, LinuxFirewallHint, LinuxFirewallKind, detect_linux_firewall_hint,
};
pub use git_dto::{git_dirty_count, git_overview_from_summary};
pub use handover::{
    Claim, FOREIGN_PORT_RETRY_DELAY, HandoverPaths, MAX_QUICK_BIND_RETRIES, MAX_UNWATCHED_RETRIES,
    QUICK_BIND_RETRY_DELAY, ServerLease, Standby, UNWATCHED_RETRY_DELAY, Waiter, bind_retry_delay,
    claim, standby_retry_delay,
};
pub use host_name::resolve_host_name;
pub use live_call::{
    LiveAnswer, LiveCaller, LiveClientMessage, LiveFrame, LiveProblem, LiveRequest,
    LiveServerMessage, LiveSpeaker, LiveStart, LiveState,
};
pub use pilot::{
    HINT_ISSUE_DONE, HINT_NO_PROVIDER, ManualTestDto, PilotControl, PilotCurrentDto,
    PilotQueueItemDto, PilotResultDto, PilotRunSource, PilotRunState, PilotSource, PilotStatusDto,
    QUEUE_STALE_SECS, pilot_hints, pilot_status_dto, queue_is_stale, step_key,
};
pub use protocol::{
    API_VERSION, AccountOptionDto, AccountSwitch, AnswerJson, ApiKeyChoiceDto, ArchiveRestoreReply,
    ArchivedChatSnapshot, BackgroundTaskDto, BackgroundTaskStateDto, BackgroundWakeupDto,
    ChatDetailDto, ChatSummaryDto, ChatSwitchOptionsDto, ChatSwitchReply, ClientWsCommand,
    ConnectCall, ConnectDto, CreateChatRequest, Dictation, DictationError, DictationReply,
    DictationResponse, EditQueuedPromptRequest, FileMatchDto, FileMatchesResponse, FileMention,
    FindFilesError, FindFilesReply, GitFileDto, GitOverviewDto, HostThemeDto, IntroductionDto,
    JoinRequest, JsonAnswer, KnownComputerDto, MeResponse, MentionError, ModelOptionDto,
    NotificationKeyResponse, NotificationsDto, OfferResponse, PairRequest, PairResponse,
    ProfileOptionDto, PromptCommandDto, PromptCommandsDto, PromptCommandsReply, PromptMentions,
    PromptSkillDto, ProviderChoiceDto, ProviderModelsDto, ProviderModelsReply, ProviderOptionDto,
    QueuedPromptDto, QueuedPromptEditError, QueuedPromptEditReply, RemoteCommand, RemoteRunState,
    RemoteServerStatus, RenameChatRequest, RespondPermissionRequest, RespondPlanRequest,
    RespondReply, RespondSetupRequest, SchedulePromptError, SchedulePromptReply,
    SchedulePromptRequest, ScheduledPromptDto, SendPromptError, SendPromptReply, SendPromptRequest,
    ServerEvent, SetChatMarkedRequest, SetConfigOptionRequest, SetupChangeDto, SetupProposalDto,
    SkillMention, StopBackgroundTaskRequest, SwitchChatAccountRequest, SwitchChatProviderRequest,
    ThemeListResponse, ThinkingOptionDto, TicketRequest, TicketResponse, WorkspaceChatsResponse,
    WorkspaceOverviewDto, WorkspaceSnapshot, is_hex_color, workspace_id_for_path,
};
pub use push::PushNotice;
pub use qr::{
    QrMatrix, build_pairing_qr_text, build_pairing_url, detect_lan_ipv4, resolve_access_url,
};
pub use read_aloud::{
    ReadAloudAt, ReadAloudCaller, ReadAloudEnded, ReadAloudFrame, ReadAloudReason,
};
pub use relay::{EditorCall, EditorSays, Pcm, PhoneLine, PhoneSays, Reach, Says};
pub use reply::Reply;
pub use routines::{
    CreateRoutineRequest, EditRoutineRequest, RoutineAction, RoutineAnswer, RoutineDto,
    RoutineError, RoutineFields, RoutineFormDto, RoutineReply, RoutineRunDto, RoutinesResponse,
    RunRoutineRequest, routine_dto, routine_id_for_request, routine_version,
};
pub use server::{RemoteServerConfig, RemoteServerHandle};
pub use smart::{SMART_CONNECT, SmartRelay, SmartStatus};
pub use state::{RemoteBridge, computer_request};
pub use usage::{
    AccountUsageDto, AccountUsageReply, AccountUsageResponse, UsageLimitDto, UsageProblem,
};
pub use ws::CLOSE_CODE_REVOKED;
