//! How events of a subagent session reach the delegating chat, and how that chat's actions
//! (answering a permission prompt, Stop) reach the subagent.

use std::path::Path;

use creso_agents::creso_mcp::delegation::DelegationStatus;
use creso_agents::{AgentRunState, LocalSessionId, place_in_launch_message};
use gpui_kit::{App, BorrowAppContext};

use super::model::{self, ChildLink};
use super::{AgentRegistry, Delegations};
use crate::agent_panel::AgentSessionState;
use crate::agent_registry::runtime::normalize_workspace_path;

/// What a subagent event changed that the delegating chat shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChildChange {
    /// A tool call started or changed.
    ToolCall(String),
    /// The subagent asks for permission.
    Permission,
}

impl AgentRegistry {
    /// The link of hidden subagent session `local_id`, when it runs a delegated subtask.
    fn child_link(canonical: &Path, local_id: LocalSessionId, cx: &App) -> Option<ChildLink> {
        cx.try_global::<Self>()?
            .workspaces
            .get(canonical)?
            .session(local_id)?
            .delegation
            .child
            .clone()
    }

    /// Whether session `local_id` runs a delegated subtask.
    pub(in crate::agent_registry) fn is_delegated_child(
        canonical: &Path,
        local_id: LocalSessionId,
        cx: &App,
    ) -> bool {
        Self::child_link(canonical, local_id, cx).is_some()
    }

    /// Shows what a subagent event changed in the delegating chat. Returns whether
    /// `local_id` is a subagent session.
    pub(in crate::agent_registry) fn mirror_child_change(
        canonical: &Path,
        local_id: LocalSessionId,
        change: &ChildChange,
        cx: &mut App,
    ) -> bool {
        let Some(link) = Self::child_link(canonical, local_id, cx) else {
            return false;
        };
        cx.update_global::<Self, _>(|reg, _| {
            let Some(runtime) = reg.workspaces.get_mut(canonical) else {
                return;
            };
            let child = runtime.session(local_id);
            let mirrored = match change {
                ChildChange::ToolCall(call_id) => child
                    .and_then(|child| {
                        child
                            .messages
                            .iter()
                            .rev()
                            .flat_map(|message| message.tool_calls.iter())
                            .find(|call| call.call_id == *call_id)
                    })
                    .map(|call| model::mirror_call(call, &link.launch_call_id)),
                ChildChange::Permission => None,
            };
            let request = child
                .and_then(|child| child.pending_permission.as_ref())
                .map(|request| model::route_permission(request, local_id, &link.agent));
            let Some(parent) = parent_mut(&mut runtime.sessions, &link.parent_chat_id) else {
                return;
            };
            if let Some(call) = mirrored {
                // `None` means the block's message is gone; the call has nowhere to show.
                let _ = place_in_launch_message(&mut parent.messages, call);
            }
            if *change == ChildChange::Permission
                && let Some(request) = request
                && parent.pending_permission.is_none()
            {
                parent.pending_permission = Some(request);
                parent.run_state = AgentRunState::WaitingForApproval;
            }
        });
        true
    }

    /// Ends the run of subagent session `local_id` after its turn ended. Returns whether it was
    /// a subagent session.
    pub(in crate::agent_registry) fn finish_delegated_turn(
        canonical: &Path,
        local_id: LocalSessionId,
        cancelled: bool,
        cx: &mut App,
    ) -> bool {
        let Some(link) = Self::child_link(canonical, local_id, cx) else {
            return false;
        };
        let error = cx
            .global::<Self>()
            .workspaces
            .get(canonical)
            .and_then(|runtime| runtime.session(local_id))
            .and_then(|child| {
                if child.run_state == AgentRunState::Error {
                    return child.last_error.clone();
                }
                // Some CLIs end the turn normally with a usage-limit notice as the answer.
                crate::agent_registry::usage_limit::last_non_empty_assistant_text(child)
                    .and_then(creso_agents::extract_usage_limit_notice)
                    .map(str::to_owned)
            });
        let (status, error) = match (cancelled, error) {
            (true, _) => (
                DelegationStatus::Cancelled,
                Some(String::from("The subagent's turn was cancelled.")),
            ),
            (false, Some(error)) => (DelegationStatus::Failed, Some(error)),
            (false, None) => (DelegationStatus::Completed, None),
        };
        Self::finish_delegation(link.run_id, status, error, cx);
        true
    }

    /// Ends the run of subagent session `local_id` after an error or exit. Returns whether it
    /// was a subagent session.
    pub(in crate::agent_registry) fn fail_delegated_session(
        canonical: &Path,
        local_id: LocalSessionId,
        error: &str,
        cx: &mut App,
    ) -> bool {
        let Some(link) = Self::child_link(canonical, local_id, cx) else {
            return false;
        };
        let error = creso_agents::creso_mcp::delegation::start_error(error);
        Self::finish_delegation(link.run_id, DelegationStatus::Failed, Some(error), cx);
        Self::release_session(link.run_id, cx);
        true
    }

    /// Cancels the runs in `canonical` whose delegating chat or subagent session is gone, for
    /// example after the chat was closed. Free while no run is going on.
    pub(in crate::agent_registry) fn cancel_orphaned_delegations(canonical: &Path, cx: &mut App) {
        let Some(delegations) = cx.try_global::<Delegations>() else {
            return;
        };
        let runtime = cx
            .try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(canonical));
        let orphans = delegations
            .book
            .orphaned_runs(canonical, |parent_chat_id, child| {
                runtime.is_some_and(|runtime| {
                    runtime.session(child).is_some()
                        && runtime
                            .sessions
                            .iter()
                            .any(|session| !session.ephemeral && session.chat_id == parent_chat_id)
                })
            });
        for run_id in orphans {
            Self::finish_delegation(
                run_id,
                DelegationStatus::Cancelled,
                Some(String::from("The delegating chat was closed.")),
                cx,
            );
        }
        let closed = cx.update_global::<Delegations, _>(|d, cx| {
            let runtime = cx.global::<Self>().workspaces.get(canonical);
            let closed = d.book.remove_closed(canonical, |chat| {
                runtime.is_some_and(|rt| rt.session_by_chat_id(chat).is_some())
            });
            for (id, _) in &closed {
                d.timers.remove(id);
            }
            closed
        });
        for (_, child) in closed {
            Self::discard_ephemeral_session(child, cx);
        }
    }

    pub(in crate::agent_registry) fn end_foreground_runs(
        canonical: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) {
        let Some(d) = cx
            .try_global::<Delegations>()
            .filter(|d| d.book.running() > 0)
        else {
            return;
        };
        let Some(parent) = cx
            .global::<Self>()
            .workspaces
            .get(canonical)
            .and_then(|rt| rt.session(local_id))
        else {
            return;
        };
        let ids: Vec<_> = d
            .book
            .runs
            .iter()
            .filter(|r| !r.background && r.belongs_to(canonical, &parent.chat_id))
            .map(|r| r.run_id)
            .collect();
        for id in ids {
            Self::finish_delegation(
                id,
                DelegationStatus::Cancelled,
                Some("The delegating turn ended.".into()),
                cx,
            );
        }
        // Completing a parent turn clears its approval bar.
        Self::surface_child_permission_of(canonical, local_id, cx);
    }

    /// Cancels every run that chat session `local_id` started (its turn was stopped or its
    /// process ended).
    pub(in crate::agent_registry) fn cancel_delegations_of_session(
        canonical: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) {
        if !cx.has_global::<Delegations>() {
            return;
        }
        let Some(chat_id) = cx
            .global::<Self>()
            .workspaces
            .get(canonical)
            .and_then(|runtime| runtime.session(local_id))
            .filter(|session| session.delegation.child.is_none())
            .map(|session| session.chat_id.clone())
        else {
            return;
        };
        let runs = cx
            .global::<Delegations>()
            .book
            .runs_of_chat(canonical, &chat_id);
        cx.update_global::<Delegations, _>(|d, _| d.book.silence(canonical, &chat_id));
        if let Some(s) = cx
            .global_mut::<Self>()
            .workspaces
            .get_mut(canonical)
            .and_then(|rt| rt.session_mut(local_id))
        {
            s.delegation.wake = None;
        }
        for run_id in runs {
            Self::finish_delegation(
                run_id,
                DelegationStatus::Cancelled,
                Some(String::from("The delegating chat stopped its turn.")),
                cx,
            );
        }
    }

    /// Stops the run shown by block `launch_call_id` in chat session `local_id`.
    pub fn stop_delegation(
        cwd: &Path,
        local_id: LocalSessionId,
        launch_call_id: &str,
        cx: &mut App,
    ) {
        if !cx.has_global::<Delegations>() || !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        let Some(chat_id) = cx
            .global::<Self>()
            .workspaces
            .get(&canonical)
            .and_then(|runtime| runtime.session(local_id))
            .map(|session| session.chat_id.clone())
        else {
            return;
        };
        let run =
            cx.global::<Delegations>()
                .book
                .run_of_launch(&canonical, &chat_id, launch_call_id);
        if let Some(run_id) = run {
            Self::finish_delegation(
                run_id,
                DelegationStatus::Cancelled,
                Some(String::from("Stopped by the user.")),
                cx,
            );
        }
    }

    /// Answers a permission prompt a subagent raised in the delegating chat `local_id`.
    /// Returns `None` when `request_id` is not a routed one.
    pub(in crate::agent_registry) fn answer_routed_permission(
        canonical: &Path,
        local_id: LocalSessionId,
        request_id: &str,
        option_id: String,
        cx: &mut App,
    ) -> Option<Result<(), creso_agents::AgentError>> {
        let (child, original) = model::parse_routed_permission(request_id)?;
        let original = original.to_owned();
        // Only the chat that started the run answers its subagent's prompts.
        let parent_chat_id = cx.update_global::<Self, _>(|reg, _| {
            let runtime = reg.workspaces.get_mut(canonical)?;
            let answering = runtime.session(local_id)?.chat_id.clone();
            let parent_chat_id = runtime
                .session(child)?
                .delegation
                .child
                .as_ref()
                .map(|link| link.parent_chat_id.clone())
                .filter(|parent_chat_id| *parent_chat_id == answering)?;
            if let Some(parent) = runtime.session_mut(local_id) {
                clear_routed_permission(parent, child);
            }
            if let Some(child_session) = runtime.session_mut(child)
                && child_session.settle_permission(&original)
                && child_session.pending_permission.is_none()
            {
                child_session.run_state = AgentRunState::Working;
            }
            Some(parent_chat_id)
        })?;
        let result = cx
            .global::<Self>()
            .hub
            .respond_permission(child, original, option_id);
        Self::surface_waiting_child_permission(canonical, &parent_chat_id, cx);
        Self::dispatch_delegation_wake(canonical, local_id, cx);
        Some(result)
    }

    /// After chat session `local_id` answered its own prompt, shows one its subagents wait on.
    pub(in crate::agent_registry) fn surface_child_permission_of(
        canonical: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) {
        if cx
            .try_global::<Delegations>()
            .is_none_or(|d| d.book.running() == 0)
        {
            return;
        }
        let chat_id = cx
            .try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(canonical))
            .and_then(|runtime| runtime.session(local_id))
            .map(|session| session.chat_id.clone());
        if let Some(chat_id) = chat_id {
            Self::surface_waiting_child_permission(canonical, &chat_id, cx);
        }
    }

    /// Shows the next subagent permission prompt waiting for chat `parent_chat_id`, once the
    /// chat has none of its own.
    pub(in crate::agent_registry) fn surface_waiting_child_permission(
        canonical: &Path,
        parent_chat_id: &str,
        cx: &mut App,
    ) {
        if !cx.has_global::<Delegations>() || !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|reg, _| {
            let Some(runtime) = reg.workspaces.get_mut(canonical) else {
                return;
            };
            let waiting = runtime.sessions.iter().find_map(|session| {
                let link = session.delegation.child.as_ref()?;
                let request = session.pending_permission.as_ref()?;
                (link.parent_chat_id == parent_chat_id)
                    .then(|| model::route_permission(request, session.local_id, &link.agent))
            });
            let Some(request) = waiting else {
                return;
            };
            if let Some(parent) = parent_mut(&mut runtime.sessions, parent_chat_id)
                && parent.pending_permission.is_none()
                && parent.pending_plan.is_none()
            {
                parent.pending_permission = Some(request);
                parent.run_state = AgentRunState::WaitingForApproval;
            }
        });
    }
}

/// Removes a prompt `child` raised from the delegating chat, so it does not wait on a run that
/// moved on or ended.
pub(super) fn clear_routed_permission(parent: &mut AgentSessionState, child: LocalSessionId) {
    let routed = parent
        .pending_permission
        .as_ref()
        .filter(|request| model::is_routed_from(request, child))
        .map(|request| request.request_id.clone());
    if let Some(request_id) = routed {
        parent.settle_permission(&request_id);
        if parent.pending_permission.is_none()
            && parent.run_state == AgentRunState::WaitingForApproval
        {
            parent.run_state = if parent.turn_started_at.is_some() {
                AgentRunState::Working
            } else {
                AgentRunState::Idle
            };
        }
    }
}

fn parent_mut<'a>(
    sessions: &'a mut [AgentSessionState],
    chat_id: &str,
) -> Option<&'a mut AgentSessionState> {
    sessions
        .iter_mut()
        .find(|session| !session.ephemeral && session.chat_id == chat_id)
}

#[cfg(test)]
mod tests {
    use super::{AgentRunState, AgentSessionState, clear_routed_permission, model};
    use creso_agents::{PermissionRequest, ProviderId};

    #[test]
    fn clearing_a_child_prompt_respects_the_queue_and_parent_turn() {
        let mut parent = AgentSessionState::new(
            1,
            "chat".into(),
            "/w".into(),
            ProviderId::Claude,
            None,
            None,
            "Chat".into(),
        );
        let local = PermissionRequest {
            request_id: "local".into(),
            title: "Test".into(),
            detail: String::new(),
            tool_name: None,
            command: None,
            file_path: None,
            crosses_sandbox_boundary: false,
            mcp_server: None,
            options: Vec::new(),
        };
        let child = model::route_permission(&local, 2, "Child");
        parent.turn_started_at = None;
        parent.ask_permission(child.clone());
        parent.ask_permission(local);
        clear_routed_permission(&mut parent, 2);
        assert_eq!(parent.run_state, AgentRunState::WaitingForApproval);
        assert!(parent.settle_permission("local"));
        parent.ask_permission(child.clone());
        clear_routed_permission(&mut parent, 2);
        assert_eq!(parent.run_state, AgentRunState::Idle);
        parent.turn_started_at = Some(std::time::Instant::now());
        parent.ask_permission(child);
        clear_routed_permission(&mut parent, 2);
        assert_eq!(parent.run_state, AgentRunState::Working);
    }
}
