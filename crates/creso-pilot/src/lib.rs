//! Creso Pilot: works through a project's agent-ready GitHub issues one at a time.
//!
//! This crate holds everything that does not need the UI: per-project settings and storage,
//! queue order, `Depends on #N` parsing and `platform:` labels, provider fallback and retry timing, continuing a chat after
//! a usage limit, the record of active runs that outlives a crash (`active_runs`), the coordinator that runs several issues at once (`fleet`), the lock that lets one run check at a time (`gate`), routines (prompts run on a schedule), the reason Play stopped right away, thinking levels, retrying failed issues, archiving results, workflow prompt placeholders, the manual test list, the agent's result report, and
//! desktop notifications. The UI drives the coordinator and runs agents, `gh`, and Git.

pub mod active_runs;
pub mod agent_settings;
pub mod archive;
pub mod continuation;
pub mod fallback;
pub mod finish;
pub mod fleet;
pub mod gate;
pub mod manual_tests;
pub mod naming;
pub mod notify;
pub mod outcome;
pub mod priority;
pub mod prompt;
pub mod queue;
pub mod restore;
pub mod resume;
pub mod retry;
pub mod routine;
pub mod settings;
pub mod stop_reason;
pub mod store;
pub mod templates;
pub mod turn_end;

pub use active_runs::{ActiveRun, ReturnPlan, RunJournal, plan_return};
pub use archive::{ArchiveOp, MAX_ARCHIVED, apply_archive_op, can_restore, waiting_on_user};
pub use continuation::{ChatStart, ContinueChat, NewChat, StartFacts, plan_chat_start};
pub use creso_agents::thinking::{ThinkingChoice, config_with_thinking, resolve_thinking};
pub use creso_core::thinking::ThinkingLevel as PilotThinking;
pub use fallback::{
    FailureKind, ProviderAvailability, classify_failure, first_available, retry_delay,
};
pub use finish::{
    FinishFacts, FinishPlan, deletes_remote_branch, plan_finish, remote_branch_already_gone,
};
pub use fleet::{FleetAction, FleetEvent, FleetMode, FleetState, Run, RunStep, StopWait};
pub use gate::{GATE_ENV_VAR, GATE_NOTE, with_gate_note};
pub use manual_tests::{ManualTestEntry, ManualTestList, ManualTestOp};
pub use naming::{chat_title, issue_branch_name, title_from_chat, worktree_path};
pub use notify::{DESKTOP_NOTIFICATIONS, send_desktop_notification};
pub use outcome::{AgentReport, ReportedResult, parse_agent_report};
pub use priority::{
    LimitKey, ProviderPick, SharedLimits, active_runs, pick_provider, release_account,
};
pub use prompt::{
    DEFAULT_WORKFLOW, PLACEHOLDERS, PromptContext, conflict_prompt, continue_takeover_prompt,
    expand_prompt, limit_resume_prompt, resume_prompt, retry_prompt, takeover_prompt,
};
pub use queue::{Platform, QueueEntry, build_queue, other_platform, parse_dependencies};
pub use restore::{IssueRestore, PilotWorktree, plan_issue_restore};
pub use resume::{
    LEFT_BEHIND_REASON, RETAINED_REASON, ResumePoint, STOPPED_REASON, StoppedRun, holds_work,
    stop_resume_point,
};
pub use retry::retryable_failures;
pub use settings::{
    AppliedTemplate, EnvVar, FinishMode, MAX_PARALLEL, MergedRemoteBranch, PilotProvider,
    PilotSettings, SLOT_ENV_VAR, provider_block_reason,
};
pub use stop_reason::{
    OtherPlatformIssue, ProviderBlock, QueueLoadFailure, StopReason, WaitingIssue,
    queue_stop_reason, unavailable_providers,
};
pub use store::{IssueResult, MAX_RESULTS, PilotStore, ResultKind, StoreError};
pub use templates::{
    EnvTemplate, TemplateError, TemplateOp, UserTemplates, apply_template, builtin_templates,
    detect_template, find_template, is_modified, sync_template, template_label,
};
pub use turn_end::{TurnFacts, TurnVerdict, judge_turn};

/// Label the Pilot sets while it works on an issue.
pub const WORKING_LABEL: &str = "agent:working";
/// Label the agent sets when it has a product question.
pub const BLOCKED_LABEL: &str = "agent:blocked";
/// Label the Pilot sets when an issue failed, so it is not picked again.
pub const FAILED_LABEL: &str = "agent:failed";
/// Label that moves an issue to the front of the queue.
pub const PRIORITY_LABEL: &str = "priority";
