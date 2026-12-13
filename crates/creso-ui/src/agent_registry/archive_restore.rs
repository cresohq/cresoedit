//! GPUI-free state of an archived chat whose agent is still loading it.
//!
//! Until the agent answers the load, the restoring chat is not in the workspace's chat list:
//! its events are only reduced into a hidden session. A permission or plan request the agent
//! sends during the load is the one thing the user must see, so it is shown in the archive
//! (row and preview) and answered from there.
//!
//! Remote Companion does not show it: the restoring chat is not in its chat list until the
//! agent has loaded it, so such a request is answered on the desktop.

use std::path::Path;
use std::time::Instant;

use creso_agents::{
    AgentEvent, AgentPlan, AgentRunState, ApprovalMode, PermissionRequest, PlanDecision,
};

use crate::agent_panel::{AgentSessionState, Effect, reduce_agent_event};

/// Error a cancelled restore ends with; the views do not show it as a failure.
pub(crate) const RESTORE_CANCELLED: &str = "Restoring the archived chat was cancelled.";

/// What one agent event means for a chat that is being restored.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RestoreStep {
    /// Still loading. `prompt_changed` when the request shown to the user changed;
    /// `auto_answer` holds `(request_id, option_id)` when the approval mode answers it.
    Loading {
        prompt_changed: bool,
        auto_answer: Option<(String, String)>,
    },
    /// The agent loaded the chat: move it into the chat list.
    Connected,
    /// The restore failed with this message: the chat stays archived.
    Failed(String),
}

/// A request of the agent that waits for the user while the chat loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RestorePrompt<'a> {
    Permission(&'a PermissionRequest),
    Plan(&'a AgentPlan),
}

/// The request `session` waits for, if any.
pub(crate) fn restore_prompt(session: &AgentSessionState) -> Option<RestorePrompt<'_>> {
    session
        .pending_permission
        .as_ref()
        .map(RestorePrompt::Permission)
        .or_else(|| session.pending_plan.as_ref().map(RestorePrompt::Plan))
}

fn prompt_key(session: &AgentSessionState) -> Option<String> {
    restore_prompt(session).map(|prompt| match prompt {
        RestorePrompt::Permission(request) => format!("permission:{}", request.request_id),
        RestorePrompt::Plan(plan) => format!("plan:{}", plan.request_id),
    })
}

/// Applies `event` to the hidden `session` of a restoring chat.
///
/// `Connected` is not reduced here: the caller moves the session into the chat list and
/// reduces it there, like for any other chat.
pub(crate) fn step_restore(
    session: &mut AgentSessionState,
    event: AgentEvent,
    mode: ApprovalMode,
    cwd: &Path,
    now: Instant,
) -> RestoreStep {
    match event {
        AgentEvent::Connected { .. } => return RestoreStep::Connected,
        AgentEvent::Error { message, .. } => return RestoreStep::Failed(message),
        AgentEvent::Exited { exit_code, .. } => {
            return RestoreStep::Failed(exit_code.map_or_else(
                || String::from("Agent exited before restoring the chat."),
                |code| format!("Agent exited with code {code} before restoring the chat."),
            ));
        }
        _ => {}
    }
    let before = prompt_key(session);
    let effect = reduce_agent_event(Some(session), event, mode, Some(cwd), now);
    let auto_answer = match effect {
        Effect::Approve {
            request_id,
            option_id,
        } => Some((request_id, option_id)),
        _ => None,
    };
    RestoreStep::Loading {
        prompt_changed: before != prompt_key(session),
        auto_answer,
    }
}

/// Clears the permission request `request_id` once the user answered it.
pub(crate) fn answer_permission(session: &mut AgentSessionState, request_id: &str) -> bool {
    if session
        .pending_permission
        .as_ref()
        .is_none_or(|request| request.request_id != request_id)
    {
        return false;
    }
    session.pending_permission = None;
    session.run_state = AgentRunState::Connecting;
    true
}

/// Records the user's decision on the pending plan and returns its request id to answer.
pub(crate) fn answer_plan(
    session: &mut AgentSessionState,
    accepted: bool,
    now: Instant,
) -> Option<String> {
    let request_id = session.pending_plan.as_ref()?.request_id.clone();
    let decision = if accepted {
        PlanDecision::Accepted
    } else {
        PlanDecision::Rejected
    };
    session.finish_plan_review(&request_id, decision, now);
    session.run_state = AgentRunState::Connecting;
    Some(request_id)
}

#[cfg(test)]
mod tests;
