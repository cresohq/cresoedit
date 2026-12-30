//! Delegated runs: a chat's agent hands a subtask to another allowed agent.
//!
//! The call arrives through CresoEdit's MCP server ([`crate::creso_mcp::delegation`]). The
//! subagent runs as a hidden session in the same project folder with the chat's approval mode and
//! no MCP servers (so it cannot delegate again). Its tool calls show inside a subagent card in
//! the delegating chat, its permission prompts appear there labeled with the agent, and its final
//! answer goes back to the waiting tool call.
//!
//! Everything that decides about a run is here, without a user interface: a [`DelegationHost`]
//! gives access to the open sessions and carries out the few actions that depend on the program.
//! The host calls the functions below for tool calls, agent events, user actions, and timers.
//!
//! Unused means free: no [`DelegationBook`] exists and nothing runs until the first call.

mod book;
mod card;
mod control;
mod finish;
mod history;
mod host;
mod knowledge;
mod note;
mod permission;
mod retry;
mod routing;
mod start;
#[cfg(test)]
mod tests;

use creso_core::agent_delegation::AgentDelegationSettings;

use crate::creso_mcp::delegation::{ResolvedTarget, fit_efforts, resolve_targets};

pub use book::DelegationBook;
pub use card::settle_interrupted_runs;
pub use control::{close_stray_child, dispatch_wake, forget_project, release_chat_children};
pub use finish::on_timer;
pub use host::{ChildSession, DelegationHost, DelegationSession, Timer};
pub use knowledge::{
    DelegationKnowledge, ProbeKey, TargetProblems, clear_known_limit, note_usage_limit, probe_key,
    record_readiness, target_problems,
};
pub use note::{next_note, wire_with_context, wire_with_note};
pub use permission::{answer_routed_permission, routed_child, surface_prompt_of};
pub use routing::{
    ChildChange, cancel_orphans, cancel_runs_of, child_change, end_foreground_runs, fail_child,
    finish_child_turn, is_child, mirror_child_change, stop_run,
};
pub use start::{DelegationCall, start};

/// Delegation state of one session.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SessionDelegation {
    /// The user let this chat's agent delegate (the per-chat switch, saved with the chat).
    pub enabled: bool,
    /// Keep a parent connected between turns while its children work.
    pub active: usize,
    /// Automatic notifications awaiting an idle turn.
    pub wake: Option<String>,
    /// Set on the hidden session that runs a delegated subtask.
    pub child: Option<ChildLink>,
    /// The agent already has the full delegation guidance (in its system prompt or an earlier
    /// message); later messages only carry the short reminder.
    pub guidance_sent: bool,
}

impl SessionDelegation {
    /// A chat's own setting, as stored.
    #[must_use]
    pub const fn enabled(enabled: bool) -> Self {
        Self {
            enabled,
            active: 0,
            wake: None,
            child: None,
            guidance_sent: false,
        }
    }
}

/// What ties a hidden subagent session to the chat that delegated to it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChildLink {
    /// Reject permission requests before considering any auto-approval policy.
    pub read_only: bool,
    /// Run id.
    pub run_id: u64,
    /// Chat that delegated.
    pub parent_chat_id: String,
    /// Tool call in that chat that shows the run.
    pub launch_call_id: String,
    /// Which agent runs (`Codex · Work · gpt-5 · effort high`).
    pub agent: String,
}

/// The targets `host` may delegate to right now.
fn targets<H: DelegationHost>(host: &H, settings: &AgentDelegationSettings) -> Vec<ResolvedTarget> {
    let mut targets = host
        .profiles()
        .map_or_default(|profiles| resolve_targets(settings, profiles));
    fit_efforts(&mut targets, |provider, model| {
        host.thought_options(provider, model)
    });
    targets
}
