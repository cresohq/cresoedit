//! Canonical domain types shared by the agent backends.

mod background;
mod command;
mod edited_files;
mod message;
mod plan;
mod provider;
mod scheduled;
mod session;
mod settings;
mod subagent;
mod tool_call;
mod usage;

pub use background::{
    AutonomousTurnCause, BackgroundTask, BackgroundTaskState, BackgroundWork, ScheduledWakeup,
    WAKEUP_GRACE, WakeupChange,
};
pub use command::AgentCommand;
pub use edited_files::collect_chat_edited_files;
pub use message::{ChatMessage, ChatMessageRole, ContextAttachment, PromptQueue, QueuedPrompt};
pub use plan::{AgentPlan, PlanDecision, PlanPhase, PlanTodo, PlanTodoStatus};
pub use provider::{ALL_PROVIDERS, CliStatus, InstallMethod, ProviderId};
pub use scheduled::{ScheduledPrompt, ScheduledPromptQueue};
pub use session::{AgentRunState, SessionSummary};
pub use settings::{AccountProfile, ApprovalMode, ConfigOption, ConfigOptionChoice, ModelInfo};
pub use subagent::{
    SubagentInfo, SubagentState, ToolCallEntry, group_tool_calls, place_in_launch_message,
    subagent_status,
};
pub use tool_call::{
    PermissionOption, PermissionOptionKind, PermissionRequest, ToolCallInfo, ToolCallStatus,
};
pub use usage::{UsageSnapshot, UsageWindow};
