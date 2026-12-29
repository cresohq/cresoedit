//! Permission prompts of subagents: shown in the delegating chat, answered to the subagent.

use std::path::Path;

use super::host::{DelegationHost, DelegationSession};
use crate::{AgentError, AgentRunState, LocalSessionId, PermissionRequest};

/// Request ids of permission prompts a subagent raised, as shown in the delegating chat.
const ROUTE_PREFIX: &str = "creso-delegate:";

/// A subagent's permission request as shown in the delegating chat: labeled with the agent, and
/// with a request id that routes the answer back to the subagent.
#[must_use]
pub(super) fn route_permission(
    request: &PermissionRequest,
    child: LocalSessionId,
    agent: &str,
) -> PermissionRequest {
    let mut routed = request.clone();
    routed.request_id = format!("{ROUTE_PREFIX}{child}:{}", request.request_id);
    routed.title = format!("Subagent {agent}: {}", request.title);
    routed
}

/// The subagent session and its own request id behind a routed request id.
#[must_use]
pub(super) fn parse_routed_permission(request_id: &str) -> Option<(LocalSessionId, &str)> {
    let rest = request_id.strip_prefix(ROUTE_PREFIX)?;
    let (child, original) = rest.split_once(':')?;
    Some((child.parse().ok()?, original))
}

/// The subagent session that raised the permission prompt `request_id` of a delegating chat, or
/// `None` when the prompt is the chat's own.
#[must_use]
pub fn routed_child(request_id: &str) -> Option<LocalSessionId> {
    parse_routed_permission(request_id).map(|(child, _)| child)
}

/// Whether `request` in the delegating chat came from subagent session `child`.
#[must_use]
pub(super) fn is_routed_from(request: &PermissionRequest, child: LocalSessionId) -> bool {
    parse_routed_permission(&request.request_id).is_some_and(|(from, _)| from == child)
}

/// Shows `request` in the delegating chat.
pub(super) fn show(chat: &mut impl DelegationSession, request: PermissionRequest) {
    chat.set_permission(Some(request));
    chat.set_run_state(AgentRunState::WaitingForApproval);
}

/// Removes a prompt `child` raised from the delegating chat, so it does not wait on a run that
/// moved on or ended.
pub(super) fn clear_routed(chat: &mut impl DelegationSession, child: LocalSessionId) {
    let routed = chat
        .permission()
        .filter(|request| is_routed_from(request, child))
        .map(|request| request.request_id.clone());
    if let Some(request_id) = routed {
        chat.settle_permission(&request_id);
        if chat.permission().is_none() && chat.run_state() == AgentRunState::WaitingForApproval {
            chat.set_run_state(if chat.is_turn_running() {
                AgentRunState::Working
            } else {
                AgentRunState::Idle
            });
        }
    }
}

/// Answers a permission prompt a subagent raised in the delegating chat `local_id`.
/// Returns `None` when `request_id` is not a routed one.
pub fn answer_routed_permission<H: DelegationHost>(
    host: &mut H,
    project: &Path,
    local_id: LocalSessionId,
    request_id: &str,
    option_id: String,
) -> Option<Result<bool, AgentError>> {
    let (child, original) = parse_routed_permission(request_id)?;
    // Only the chat that started the run answers its subagent's prompts.
    let answering = host.session(project, local_id)?.chat_id().to_owned();
    let parent_chat_id = host
        .session(project, child)?
        .delegation()
        .child
        .as_ref()
        .map(|link| link.parent_chat_id.clone())
        .filter(|parent_chat_id| *parent_chat_id == answering)?;
    if let Some(parent) = host.session_mut(project, local_id) {
        clear_routed(parent, child);
    }
    let open = host.session_mut(project, child).is_some_and(|session| {
        let open = session.settle_permission(original);
        if open && session.permission().is_none() {
            session.set_run_state(AgentRunState::Working);
        }
        open
    });
    let result = if open {
        host.answer_permission(child, original.to_owned(), option_id)
            .map(|()| true)
    } else {
        Ok(false)
    };
    surface_waiting(host, project, &parent_chat_id);
    super::control::dispatch_wake(host, project, local_id);
    Some(result)
}

/// After chat session `local_id` answered its own prompt, shows one its subagents wait on.
pub fn surface_prompt_of<H: DelegationHost>(
    host: &mut H,
    project: &Path,
    local_id: LocalSessionId,
) {
    if host.book().is_none_or(|book| book.running() == 0) {
        return;
    }
    let chat_id = host
        .session(project, local_id)
        .map(|session| session.chat_id().to_owned());
    if let Some(chat_id) = chat_id {
        surface_waiting(host, project, &chat_id);
    }
}

/// Shows the next subagent permission prompt waiting for chat `parent_chat_id`, once the chat
/// has none of its own.
pub(super) fn surface_waiting<H: DelegationHost>(
    host: &mut H,
    project: &Path,
    parent_chat_id: &str,
) {
    if host.book().is_none() {
        return;
    }
    let waiting = host.sessions(project).iter().find_map(|session| {
        let link = session.delegation().child.as_ref()?;
        let request = session.permission()?;
        (link.parent_chat_id == parent_chat_id)
            .then(|| route_permission(request, session.local_id(), &link.agent))
    });
    let Some(request) = waiting else {
        return;
    };
    if let Some(parent) = host.chat_mut(project, parent_chat_id)
        && parent.permission().is_none()
        && !parent.has_pending_plan()
    {
        show(parent, request);
    }
}
