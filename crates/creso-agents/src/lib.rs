//! Pure-Rust multi-agent CLI engine for CresoEdit.
//!
//! Integrates Antigravity, Claude Code, Codex, and Cursor behind a unified async event model.

pub mod chat_files;
pub mod chat_search;
pub mod claude_mode;
pub mod cli_manager;
pub mod cpu_priority;
pub mod credentials;
pub mod creso_mcp;
pub mod custom_server;
pub mod delegation;
pub mod error;
pub mod events;
mod global_instructions;
pub mod hub;
mod image_attachment;
pub mod kept;
mod lossy_lines;
mod mcp;
pub mod model;
mod model_probe;
pub mod ollama;
mod oneshot;
pub mod profiles;
mod prompt_format;
mod protocol;
mod quota;
mod remote;
mod rewind;
mod server_chat;
mod server_http;
mod stored_chat;
#[cfg(test)]
mod test_fixtures;
#[cfg(all(test, unix))]
mod test_support;
pub mod thinking;
mod workspace_trust;

pub use chat_files::{ArchivedChat, SearchMessage};
pub use creso_mcp::delegation::ChatDelegation;
pub use stored_chat::{
    MAX_CHAT_TITLE_CHARS, StoredChat, StoredPromptQueue, TargetBinding, chat_creation_order,
    clamp_chat_title, earlier_chats_dir, next_chat_id,
};

pub use chat_search::{ChatMatch, ChatSearchQuery, Snippet, search_chat};
pub use cli_manager::{
    AccountLogin, CLAUDE_CLI_DETECTED_DETAIL, InstallPreview, PI_CLI_DETECTED_DETAIL,
    TerminalLogin, cli_search_disabled, detect_clis, find_standalone_claude_cli,
    find_standalone_pi_cli, install_preview, install_unavailable, probe_account_hint,
    resolve_binary, spawn_account_login, spawn_install_cli, spawn_update_cli, terminal_login,
    update_shell_command,
};
pub use credentials::{API_KEY_ACCOUNT_LABEL, ApiKey, CredentialStore};
pub use custom_server::{
    CUSTOM_SERVER_PROVIDERS, CustomServer, CustomServerBackend, LLAMA_CPP_BASE_URL,
    LM_STUDIO_BASE_URL, ServerCheck, ServerModel, check_server, custom_server_profile_id,
    normalize_base_url, supports_custom_server,
};
pub(crate) use error::option_error;
pub use error::{AgentError, is_setting_error};
pub use events::{AgentEvent, CliTaskEvent, LocalSessionId, SteerOutcome};
pub use hub::{
    ACCOUNT_SWITCH_HANDOFF_BUDGET, AgentHub, CwdRestore, PLAN_CONTINUE_PROMPT, SessionAccess,
    SessionCommand, SessionLaunchSpec, format_account_switch_handoff,
    format_prompt_with_attachments,
};
pub use image_attachment::{AttachedImage, MAX_CLIPBOARD_IMAGE_BYTES};
pub use mcp::McpServer;
pub use model::{
    ALL_PROVIDERS, AccountProfile, ActiveSubagent, AgentCommand, AgentPlan, AgentRunState,
    ApprovalMode, AutonomousTurnCause, BackgroundTask, BackgroundTaskState, BackgroundWork,
    ChatMessage, ChatMessageRole, CliStatus, ConfigOption, ConfigOptionChoice, ContextAttachment,
    ExternalTool, ImportedFrom, InstallMethod, McpCall, ModelInfo, PendingUsageLimitContinue,
    PermissionOption, PermissionOptionKind, PermissionRequest, PlanDecision, PlanPhase, PlanTodo,
    PlanTodoStatus, PromptQueue, ProviderId, QueuedPrompt, ResetCredit, ResetCreditStatus,
    ResetCredits, ResetOutcome, ResetTimeSource, ScheduledPrompt, ScheduledPromptQueue,
    ScheduledWakeup, SplitToolCalls, SubagentBlock, SubagentInfo, SubagentState, SubagentStatus,
    ToolCallEntry, ToolCallInfo, ToolCallStatus, USAGE_LIMIT_CONTINUE_PROMPT,
    USAGE_LIMIT_MAX_WAIT_SECS, USAGE_LIMIT_MIN_WAIT_SECS, USAGE_LIMIT_RESET_MARGIN_SECS, UsageCost,
    UsageLimitDecision, UsageLimitTurnInput, UsageSnapshot, UsageWindow, WAKEUP_GRACE,
    WakeupChange, active_subagents, collect_chat_edited_files, decide_usage_limit_continue,
    extract_usage_limit_notice, group_tool_calls, is_safe_workspace_path, is_usage_limit_error,
    last_non_empty_assistant_text, local_time, parse_reset_time_from_text, place_in_launch_message,
    place_mentions, resolve_reset_time, split_tool_calls, stop_orphaned_subagents, subagent_status,
};
pub use model_probe::{ProbedModels, probe_models};
pub use ollama::{
    DEFAULT_OLLAMA_HOST, OLLAMA_PROFILE_LABEL, OllamaBackend, OllamaSettings, fetch_ollama_models,
    normalize_host, ollama_profile_id, supports_ollama,
};
pub use oneshot::{
    CODEX_FAST_MODEL, oneshot_low_effort_config, oneshot_model_choice, pick_fast_oneshot_model,
};
pub use profiles::{
    AgentProfilesConfig, ChatProfile, ChatStartOptions, ProfilesChange, ProfilesDiskCheck,
    ProfilesFileSync, ProfilesWrite, WorkspaceAgentPrefs,
};
pub use prompt_format::{HANDOFF_CHANGED_FILES_LIMIT, HandoffFileChange, format_history_handoff};
pub use protocol::codex::{new_idempotency_key, read_codex_rate_limits, redeem_codex_reset_credit};
pub use quota::{AccountQuota, QuotaProbeSpec, cached_account_quota, read_account_quota};
pub use rewind::{CodexCheckpoint, RewindConflict, RewindPlan, RewindPreview, RewindResult};
pub use workspace_trust::{is_workspace_trust_error, trust_workspace};
