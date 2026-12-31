//! Canonical domain types shared by the agent backends.

mod background;
mod command;
mod edited_files;
mod imported;
mod mention;
mod message;
mod plan;
mod provider;
mod reset_credits;
mod scheduled;
mod session;
mod settings;
mod subagent;
mod tool_call;
mod usage;
mod usage_limit;

pub use background::{
    AutonomousTurnCause, BackgroundTask, BackgroundTaskState, BackgroundWork, ScheduledWakeup,
    WAKEUP_GRACE, WakeupChange,
};
pub use command::AgentCommand;
pub use edited_files::collect_chat_edited_files;
pub use imported::{ExternalTool, ImportedFrom};
pub use mention::place_mentions;
pub use message::{
    ChatMessage, ChatMessageRole, ContextAttachment, PromptQueue, QueuedPrompt,
    last_non_empty_assistant_text,
};
pub use plan::{AgentPlan, PlanDecision, PlanPhase, PlanTodo, PlanTodoStatus};
pub use provider::{ALL_PROVIDERS, CliStatus, InstallMethod, ProviderId};
pub use reset_credits::{ResetCredit, ResetCreditStatus, ResetCredits, ResetOutcome};
pub use scheduled::{ScheduledPrompt, ScheduledPromptQueue};
pub use session::AgentRunState;
pub use settings::{AccountProfile, ApprovalMode, ConfigOption, ConfigOptionChoice, ModelInfo};
pub use subagent::{
    ActiveSubagent, SplitToolCalls, SubagentBlock, SubagentInfo, SubagentState, SubagentStatus,
    ToolCallEntry, active_subagents, group_tool_calls, place_in_launch_message, split_tool_calls,
    stop_orphaned_subagents, subagent_status,
};
pub use tool_call::{
    McpCall, PermissionOption, PermissionOptionKind, PermissionRequest, ToolCallInfo,
    ToolCallStatus, is_safe_workspace_path,
};
pub(crate) use tool_call::{has_parent_or_tilde, normalize_lexical_path};
pub(crate) use usage::parse_reset_epoch_secs;
pub use usage::{UsageCost, UsageSnapshot, UsageWindow};
pub use usage_limit::{
    PendingUsageLimitContinue, ResetTimeSource, USAGE_LIMIT_CONTINUE_PROMPT,
    USAGE_LIMIT_MAX_WAIT_SECS, USAGE_LIMIT_MIN_WAIT_SECS, USAGE_LIMIT_RESET_MARGIN_SECS,
    UsageLimitDecision, UsageLimitTurnInput, decide_usage_limit_continue,
    extract_usage_limit_notice, is_usage_limit_error, local_time, parse_reset_time_from_text,
    resolve_reset_time,
};
