//! The MCP controls operate only on runs owned by the requesting project and chat.
use creso_agents::creso_mcp::delegation::{DelegationRequest, DelegationStatus};
use creso_agents::{ChatMessageRole, LocalSessionId};
use creso_core::agent_delegation::AgentDelegationSettings;
use gpui_kit::{App, BorrowAppContext};
use std::path::Path;
use std::time::{Duration, Instant};

use super::history::{self, ENDED, LIFETIME, Reply};
use super::{AgentRegistry, AgentSessionState, Delegations, RunEntry, model};

impl AgentRegistry {
    pub(super) fn run_session<'a>(run: &RunEntry, cx: &'a App) -> Option<&'a AgentSessionState> {
        cx.try_global::<Self>()?
            .workspaces
            .get(&run.project)?
            .session(run.child)
    }

    pub(super) fn run_titles(run: &RunEntry, cx: &App) -> Vec<String> {
        let messages = Self::run_session(run, cx)
            .and_then(|s| s.messages.get(run.first_message..))
            .unwrap_or_default();
        history::titles(messages.iter().flat_map(|m| m.tool_calls.iter()))
    }

    pub(super) fn control_delegation(
        project: &Path,
        chat: &str,
        request: DelegationRequest,
        settings: &AgentDelegationSettings,
        reply: Reply,
        cx: &mut App,
    ) -> Result<(), String> {
        let ids = match &request {
            DelegationRequest::Start(_) => return Err("Expected a run id.".into()),
            DelegationRequest::Wait { run_ids, .. } => run_ids.as_slice(),
            DelegationRequest::Cancel(id)
            | DelegationRequest::Status(id)
            | DelegationRequest::Continue { run_id: id, .. } => std::slice::from_ref(id),
        };
        let book = &cx.default_global::<Delegations>().book;
        if !ids.iter().all(|id| book.owned(*id, project, chat)) {
            return Err("Unknown run in this chat. Start a new task with delegate_task.".into());
        }
        match request {
            DelegationRequest::Status(id) | DelegationRequest::Cancel(id) => {
                if matches!(request, DelegationRequest::Cancel(_)) {
                    Self::finish_delegation(
                        id,
                        DelegationStatus::Cancelled,
                        Some("Stopped by the delegating agent.".into()),
                        cx,
                    );
                }
                let result = cx
                    .global::<Delegations>()
                    .book
                    .status(id, &|r| Self::run_titles(r, cx));
                let _ = reply.try_send(Ok(result));
            }
            DelegationRequest::Wait {
                run_ids,
                mode,
                timeout_seconds,
            } => {
                let timeout = Duration::from_secs(timeout_seconds);
                cx.update_global::<Delegations, _>(|d, cx| {
                    if let Some(wait) = d
                        .book
                        .wait(run_ids, mode, timeout, reply, &|r| Self::run_titles(r, cx))
                    {
                        let timer = cx.spawn(async move |cx| {
                            cx.background_executor().timer(timeout).await;
                            cx.update(|cx| {
                                cx.update_global::<Delegations, _>(|d, cx| {
                                    d.book.answer_wait(wait, &|r| Self::run_titles(r, cx));
                                    d.waits.remove(&wait);
                                });
                            });
                        });
                        d.waits.insert(wait, timer);
                    }
                });
            }
            DelegationRequest::Continue {
                run_id,
                message,
                background,
            } => {
                Self::follow_up(run_id, &message, background, settings, reply, cx)?;
            }
            DelegationRequest::Start(_) => return Err("Expected a run id.".into()),
        }
        Ok(())
    }

    fn follow_up(
        id: u64,
        message: &str,
        background: bool,
        settings: &AgentDelegationSettings,
        reply: Reply,
        cx: &mut App,
    ) -> Result<(), String> {
        let book = &cx.global::<Delegations>().book;
        if !book.can_start(settings.max_parallel) {
            return Err("Parallel subagent limit reached. Wait for a task to finish.".into());
        }
        let prior = book
            .history
            .finished
            .get(&id)
            .filter(|r| r.can_continue(Instant::now()))
            .ok_or(ENDED)?;
        let old = &prior.entry;
        let target = Self::delegation_targets(settings, cx)
            .into_iter()
            .find(|t| model::same_account(&old.target, t))
            .ok_or("The previous target is no longer available.")?;
        if let Some(role) = &old.role
            && (!target.roles.contains(role) || (!old.read_only && settings.role(role).read_only))
        {
            return Err("The role changed. Start a new task with delegate_task.".into());
        }
        let child = Self::run_session(old, cx)
            .filter(|s| s.hub_connected && !s.run_state.is_busy())
            .ok_or(ENDED)?;
        let parent = cx
            .global::<Self>()
            .workspaces
            .get(&old.project)
            .and_then(|rt| rt.session_by_chat_id(&old.parent_chat_id))
            .ok_or(ENDED)?;
        if child.cwd != parent.cwd
            || child.full_auto && !parent.full_auto
            || !parent
                .messages
                .iter()
                .any(|m| m.tool_calls.iter().any(|c| c.call_id == old.launch_call_id))
        {
            return Err(ENDED.into());
        }
        let mut run = RunEntry {
            run_id: 0,
            child: old.child,
            project: old.project.clone(),
            parent_chat_id: old.parent_chat_id.clone(),
            launch_call_id: old.launch_call_id.clone(),
            target,
            reply: None,
            started: Instant::now(),
            read_only: old.read_only,
            role: old.role.clone(),
            background,
            first_message: child.messages.len(),
            initial_tokens: child.usage.total_tokens(),
            initial_cost: child.usage.cost.as_ref().map_or(0.0, |c| c.amount),
            fallback: super::model::RunFallback::default(),
        };
        let d = cx.default_global::<Delegations>();
        d.timers.remove(&id);
        d.book.release(id);
        run.run_id = d.book.next_run_id();
        if !Self::dispatch_prompt_now(&run.project, run.child, message, &[], cx) {
            Self::discard_ephemeral_session(run.child, cx);
            return Err(ENDED.into());
        }
        cx.update_global::<Self, _>(|reg, _| {
            if let Some(rt) = reg.workspaces.get_mut(&run.project) {
                if let Some(link) = rt
                    .session_mut(run.child)
                    .and_then(|s| s.delegation.child.as_mut())
                {
                    link.run_id = run.run_id;
                }
                if let Some(parent) = rt
                    .sessions
                    .iter_mut()
                    .find(|s| !s.ephemeral && s.chat_id == run.parent_chat_id)
                {
                    model::resume_launch(&mut parent.messages, &run.launch_call_id, message);
                }
            }
        });
        Self::record_run(run, Duration::from_secs(settings.timeout_secs()), reply, cx);
        Ok(())
    }

    pub(in crate::agent_registry) fn release_chat_children(
        project: &Path,
        chat: &str,
        cx: &mut App,
    ) {
        let Some(d) = cx.try_global::<Delegations>() else {
            return;
        };
        let ids: Vec<_> = d
            .book
            .history
            .finished
            .iter()
            .filter(|(_, r)| r.entry.belongs_to(project, chat))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            Self::release_session(id, cx);
        }
    }

    pub(in crate::agent_registry) fn forget_delegations(project: &Path, cx: &mut App) {
        if !cx.has_global::<Delegations>() {
            return;
        }
        cx.update_global::<Delegations, _>(|d, _| {
            for (id, _) in d.book.remove_closed(project, |_| false) {
                d.timers.remove(&id);
            }
        });
    }

    pub(in crate::agent_registry) fn close_autonomous_child(
        project: &Path,
        child: LocalSessionId,
        event: &creso_agents::AgentEvent,
        cx: &mut App,
    ) -> bool {
        use creso_agents::AgentEvent;
        if !matches!(
            event,
            AgentEvent::AutonomousTurnStarted { .. }
                | AgentEvent::PermissionRequested { .. }
                | AgentEvent::ToolCallUpdated { .. }
                | AgentEvent::WakeupChanged { .. }
                | AgentEvent::BackgroundTaskUpdated { .. }
        ) {
            return false;
        }
        let Some(d) = cx.try_global::<Delegations>() else {
            return false;
        };
        let Some(link) = cx
            .global::<Self>()
            .workspaces
            .get(project)
            .and_then(|rt| rt.session(child))
            .and_then(|s| s.delegation.child.as_ref())
        else {
            return false;
        };
        if d.book.run_of_child(child).is_some() {
            return false;
        }
        Self::release_session(link.run_id, cx);
        true
    }

    pub(super) fn retain_for_follow_up(id: u64, cx: &mut App) {
        let timer = cx.spawn(async move |cx| {
            cx.background_executor().timer(LIFETIME).await;
            cx.update(|cx| Self::release_session(id, cx));
        });
        cx.default_global::<Delegations>().timers.insert(id, timer);
    }

    pub(super) fn release_session(id: u64, cx: &mut App) {
        let d = cx.default_global::<Delegations>();
        if let Some(child) = d.book.release(id) {
            d.timers.remove(&id);
            Self::discard_ephemeral_session(child, cx);
        }
    }

    pub(super) fn queue_wake(project: &Path, chat: &str, message: String, cx: &mut App) {
        let Some(local_id) = cx.update_global::<Self, _>(|reg, _| {
            let parent = reg
                .workspaces
                .get_mut(project)?
                .sessions
                .iter_mut()
                .find(|s| !s.ephemeral && s.chat_id == chat)?;
            if let Some(pending) = &mut parent.delegation.wake {
                pending.push('\n');
                pending.push_str(&message);
            } else {
                parent.delegation.wake = Some(message);
            }
            Some(parent.local_id)
        }) else {
            return;
        };
        Self::dispatch_delegation_wake(project, local_id, cx);
    }

    pub(in crate::agent_registry) fn dispatch_delegation_wake(
        project: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) {
        if !cx.has_global::<Delegations>() {
            return;
        }
        let Some(parent) = cx
            .global::<Self>()
            .workspaces
            .get(project)
            .and_then(|rt| rt.session(local_id))
        else {
            return;
        };
        if parent.delegation.wake.is_none()
            || parent.run_state.is_busy()
            || !parent.hub_connected
            || parent.pending_plan.is_some()
            || parent.rewinding
            || !parent.prompt_queue.is_empty()
        {
            return;
        }
        let enabled = parent.delegation.enabled
            && crate::host::config(cx).is_some_and(|c| {
                c.agent_delegation.is_active() && c.agent_delegation.wake_on_finish
            });
        if let Some(message) = cx.update_global::<Self, _>(|reg, _| {
            reg.workspaces
                .get_mut(project)?
                .session_mut(local_id)?
                .delegation
                .wake
                .take()
        }) && enabled
        {
            Self::dispatch_prompt_with_files(
                project,
                local_id,
                &message,
                &[],
                &[],
                ChatMessageRole::System,
                cx,
            );
        }
    }
}
