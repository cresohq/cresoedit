//! Asynchronous events streamed from background agent processes and CLI tasks to the UI.

use std::sync::Arc;

use crate::{
    AgentCommand, AgentPlan, AutonomousTurnCause, BackgroundTask, CliStatus, ConfigOption,
    ModelInfo, PermissionRequest, PlanTodo, ProviderId, SessionSummary, ToolCallInfo,
    UsageSnapshot, WakeupChange,
};

/// Local numeric session identifier assigned by [`crate::AgentHub`].
pub type LocalSessionId = u64;

/// Events emitted by live agent sessions and background queries.
#[derive(Debug, Clone)]
pub enum AgentEvent {
    /// A session completed its protocol handshake and is ready for prompts.
    Connected {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Provider-assigned session or thread ID.
        remote_session_id: String,
        /// Available models reported by the provider.
        models: Vec<ModelInfo>,
        /// Dynamic configuration options (model, effort, mode, speed).
        config_options: Vec<ConfigOption>,
        /// Signed-in account label, if known.
        account_label: Option<String>,
        /// Whether the protocol connection accepts inline images.
        supports_images: bool,
        /// Whether the agent takes messages into a running turn ([`crate::AgentHub::steer_prompt`]).
        supports_steering: bool,
        /// Stored session or thread the CLI could not continue. When set, `remote_session_id` is
        /// a fresh session that does not know the earlier conversation.
        resume_failed: Option<String>,
    },
    /// The agent answered a message steered into the running turn.
    SteerFinished {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Queue ID passed to [`crate::AgentHub::steer_prompt`].
        prompt_id: u64,
        /// Whether the running turn took the message.
        outcome: SteerOutcome,
    },
    /// A provider supplied the display name for a live chat.
    TitleUpdated {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Provider-assigned session or thread ID.
        remote_session_id: String,
        /// Display name from the provider.
        title: String,
    },
    /// Incremental assistant text chunk arrived.
    TextDelta {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Appended text delta.
        delta: String,
    },
    /// Incremental assistant reasoning/thinking chunk arrived.
    ThinkingDelta {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Appended thought delta.
        delta: String,
    },
    /// A tool call started, updated, or completed.
    ToolCallUpdated {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Latest state of the tool call.
        tool_call: ToolCallInfo,
    },
    /// The agent paused and requires explicit user approval.
    PermissionRequested {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Approval prompt details and choices.
        request: PermissionRequest,
    },
    /// Cursor ACP requested explicit plan approval (`cursor/create_plan`).
    PlanRequested {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Structured plan awaiting accept / reject.
        plan: AgentPlan,
    },
    /// Cursor ACP pushed an updated todo list (`cursor/update_todos`).
    TodosUpdated {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Latest todos (already merged or replaced by the protocol adapter).
        todos: Vec<PlanTodo>,
        /// Whether these todos should merge into the existing plan checklist.
        merge: bool,
    },
    /// ACP progress checklist snapshot.
    AcpPlanUpdated {
        /// Local session identifier.
        local_id: LocalSessionId,
        /// Complete list of current entries.
        todos: Vec<PlanTodo>,
    },
    /// Runtime configuration options changed (e.g. after switching model or mode).
    ConfigOptionsUpdated {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Updated configuration controls.
        options: Vec<ConfigOption>,
    },
    /// The agent replaced its list of available slash commands.
    CommandsUpdated {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Complete command list in the provider's order.
        commands: Arc<[AgentCommand]>,
    },
    /// Updated session token counters or account quota telemetry arrived.
    UsageUpdated {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Latest usage snapshot.
        usage: UsageSnapshot,
    },
    /// Account identity and usage refreshed for a live session.
    AccountUpdated {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Human-readable account identity (email/plan), if signed in.
        account_label: Option<String>,
        /// Latest usage snapshot.
        usage: UsageSnapshot,
    },
    /// Historical chat sessions were retrieved for a provider/profile.
    SessionsListed {
        /// Provider whose sessions were listed.
        provider: ProviderId,
        /// Profile ID used to list the sessions.
        profile_id: Option<String>,
        /// Discovered conversations ordered newest-first when available.
        sessions: Vec<SessionSummary>,
    },
    /// Codex completed an attributable turn, immediately before its completion event.
    CodexCheckpointRecorded {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Turn identifier and undo data.
        checkpoint: crate::CodexCheckpoint,
    },
    /// The agent started a turn with no prompt of ours open (a wake-up fired, a background
    /// task finished). It streams like any turn and ends with [`AgentEvent::TurnCompleted`].
    /// Sent again with a more precise cause while the turn runs.
    AutonomousTurnStarted {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// What started the turn.
        cause: AutonomousTurnCause,
    },
    /// A background task started, changed, or ended (terminal [`BackgroundTask::state`]).
    BackgroundTaskUpdated {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Latest state of the task.
        task: BackgroundTask,
    },
    /// The agent scheduled or cancelled a wake-up for itself.
    WakeupChanged {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// New wake-up, or its cancellation.
        change: WakeupChange,
    },
    /// The active turn finished cleanly.
    TurnCompleted {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Optional protocol stop reason (`"end_turn"`, `"cancelled"`, etc.).
        stop_reason: Option<String>,
    },
    /// A recoverable or turn-level error occurred.
    Error {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// User-readable error description.
        message: String,
    },
    /// The underlying CLI subprocess terminated.
    Exited {
        /// Local hub session ID.
        local_id: LocalSessionId,
        /// Process exit code if available.
        exit_code: Option<i32>,
    },
}

/// What happened to a message steered into a running turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SteerOutcome {
    /// The running turn took the message; the agent reads it at its next step.
    Injected,
    /// The turn ended first or cannot take messages: send it as the next prompt instead.
    Requeue,
}

/// Progress events streamed while installing, updating, or signing into a CLI.
#[derive(Debug, Clone)]
pub enum CliTaskEvent {
    /// One line of live installer/updater/login output.
    LogLine {
        /// Provider being operated on.
        provider: ProviderId,
        /// Output line (stdout or stderr).
        line: String,
    },
    /// Operation finished with a refreshed [`CliStatus`].
    Finished {
        /// Provider that was operated on.
        provider: ProviderId,
        /// Whether the command exited cleanly.
        success: bool,
        /// Re-probed CLI status after the command finished.
        status: CliStatus,
        /// Summary status message for the UI.
        message: String,
    },
}
