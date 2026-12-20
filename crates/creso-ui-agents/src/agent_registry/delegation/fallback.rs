//! When no agent can run a delegated task: a **Skipped** block in the delegating chat, and one
//! retry on the next ready target after a subagent hits its usage limit mid-run.

use std::path::Path;

use creso_agents::creso_mcp::delegation::{
    DelegateRequest, DelegationOutcome, DelegationStatus, ResolvedTarget, SelectionContext,
    select_target, skip_message,
};
use creso_agents::is_usage_limit_error;
use gpui_kit::{App, BorrowAppContext};
use tracing::info;

use super::{AgentRegistry, Delegations, add_launch, model};

/// How a run whose agent failed goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum AfterFailure {
    /// It ends with this status and error.
    End(DelegationStatus, Option<String>),
    /// It runs again on another target.
    Retried,
}

/// The task to run again after `failed` hit its usage limit, or `None` when the original call
/// named its target without a role (CresoEdit never swaps an explicitly named target).
#[must_use]
pub(super) fn retry_request(request: &DelegateRequest) -> Option<DelegateRequest> {
    if request.target.is_some() && request.role.is_none() {
        return None;
    }
    let mut retry = request.clone();
    retry.target = None;
    Some(retry)
}

/// The note on a run that moved from `failed` to `next`.
#[must_use]
pub(super) fn retry_note(failed: &ResolvedTarget, problem: &str, next: &ResolvedTarget) -> String {
    format!(
        "{} hit its usage limit ({problem}), so CresoEdit retried the task on {}.",
        failed.label(),
        next.label()
    )
}

impl AgentRegistry {
    /// Shows a call no agent could run as a **Skipped** block with `reason` in the chat.
    pub(super) fn show_skipped_launch(
        canonical: &Path,
        chat_id: &str,
        request: &DelegateRequest,
        reason: &str,
        cx: &mut App,
    ) {
        let run_id = cx.default_global::<Delegations>().book.next_run_id();
        let label = request.role.as_deref().unwrap_or("delegate_task");
        cx.update_global::<Self, _>(|reg, cx| {
            let Some(session) = reg.workspaces.get_mut(canonical).and_then(|runtime| {
                runtime
                    .sessions
                    .iter_mut()
                    .find(|s| !s.ephemeral && s.chat_id == chat_id)
            }) else {
                return;
            };
            let mut info = model::launch_info(label, &request.title, &request.task);
            info.agent = None;
            let call_id = add_launch(session, run_id, info, &request.task);
            model::finish_launch(
                &mut session.messages,
                &call_id,
                &DelegationOutcome::skipped(reason),
            );
            let local_id = session.local_id;
            reg.persist_live_session_inner(canonical, local_id, cx);
        });
        Self::notify_workspace_windows(canonical, cx);
    }

    /// Decides how run `run_id` goes on after its agent ended with `status` and `error`. A
    /// usage limit retries the task once on the next ready target with the same role; without
    /// one, the run ends as skipped. Other endings stay as they are.
    pub(super) fn after_failure(
        run_id: u64,
        status: DelegationStatus,
        error: Option<String>,
        cx: &mut App,
    ) -> AfterFailure {
        let retryable = cx
            .try_global::<Delegations>()
            .and_then(|d| d.book.runs.iter().find(|run| run.run_id == run_id))
            .is_some_and(|run| run.fallback.retryable);
        let limited = status == DelegationStatus::Failed
            && error.as_deref().is_some_and(is_usage_limit_error);
        if !limited || !retryable {
            return AfterFailure::End(status, error);
        }
        match Self::retry_on_next_target(run_id, cx) {
            Ok(()) => AfterFailure::Retried,
            Err(reason) => AfterFailure::End(DelegationStatus::Skipped, Some(reason)),
        }
    }

    /// Starts run `run_id` again on the next ready target. Returns the skip reason otherwise.
    fn retry_on_next_target(run_id: u64, cx: &mut App) -> Result<(), String> {
        let Some(run) = cx
            .try_global::<Delegations>()
            .and_then(|d| d.book.runs.iter().find(|run| run.run_id == run_id))
        else {
            return Err(String::from("The run already ended."));
        };
        let failed = run.target.clone();
        let canonical = run.project.clone();
        let chat_id = run.parent_chat_id.clone();
        let launch_call_id = run.launch_call_id.clone();
        let old_child = run.child;
        let mut tried = run.fallback.tried.clone();
        let original = run.fallback.request.clone();
        let problems = Self::target_problems(cx);
        let problem = problems
            .limit(&failed)
            .unwrap_or_else(|| String::from("usage limit"));
        let role = original.as_ref().and_then(|request| request.role.clone());
        let what = role
            .as_deref()
            .map_or_else(|| String::from("this task"), |role| format!("`{role}`"));
        let skip = || skip_message(&what, &[(&failed, problem.clone())], role.as_deref());
        let Some(request) = original.as_ref().and_then(retry_request) else {
            return Err(skip());
        };
        let Some(settings) = crate::host::config(cx)
            .map(|config| config.agent_delegation.clone())
            .filter(creso_core::agent_delegation::AgentDelegationSettings::is_active)
        else {
            return Err(skip());
        };
        let timeout = std::time::Duration::from_secs(settings.timeout_secs());
        let parent = Self::delegating_parent(&canonical, &chat_id, cx).map_err(|_| skip())?;
        let targets = Self::delegation_targets(&settings, cx);
        let known = |target: &ResolvedTarget| problems.of(target);
        let context = SelectionContext {
            chat_provider: Some(parent.provider),
            settings: &settings,
            problem: &known,
            tried: &tried,
        };
        let selection = select_target(&targets, &request, &context).map_err(|_| skip())?;
        let next = selection.target.clone();
        let mut note = retry_note(&failed, &problem, &next);
        if let Some(extra) = selection.note {
            note.push(' ');
            note.push_str(&extra);
        }
        let spec =
            Self::delegation_spec(&canonical, &parent, &next, &request, cx).map_err(|_| skip())?;
        let (child, _) = Self::spawn_delegated_session(
            &canonical,
            &chat_id,
            run_id,
            spec,
            &next,
            &request,
            parent,
            Some(&launch_call_id),
            cx,
        )
        .map_err(|_| skip())?;
        info!(run_id, child, agent = %next.label(), "Retrying delegated task after a usage limit");
        tried.push(next.id.clone());
        let agent = next.label();
        cx.update_global::<Delegations, _>(|d, cx| {
            if let Some(run) = d.book.runs.iter_mut().find(|run| run.run_id == run_id) {
                run.child = child;
                run.target = next;
                run.first_message = 0;
                run.initial_tokens = 0;
                run.initial_cost = 0.0;
                run.fallback = model::RunFallback {
                    request: None,
                    tried,
                    note: Some(note.clone()),
                    retryable: true,
                };
            }
            // The retried target gets the full time limit.
            let timer = Self::run_timer(run_id, timeout, cx);
            d.timers.insert(run_id, timer);
        });
        cx.update_global::<Self, _>(|reg, _| {
            if let Some(parent) = reg.workspaces.get_mut(&canonical).and_then(|runtime| {
                runtime
                    .sessions
                    .iter_mut()
                    .find(|s| !s.ephemeral && s.chat_id == chat_id)
            }) {
                model::retarget_launch(&mut parent.messages, &launch_call_id, &agent, &note);
                super::routing::clear_routed_permission(parent, old_child);
            }
        });
        Self::discard_ephemeral_session(old_child, cx);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use creso_agents::ProviderId;

    fn request(target: Option<&str>, role: Option<&str>) -> DelegateRequest {
        DelegateRequest {
            task: String::from("t"),
            title: String::from("t"),
            target: target.map(str::to_owned),
            role: role.map(str::to_owned),
            background: false,
            read_only: true,
            files: Vec::new(),
        }
    }

    fn target(provider: ProviderId) -> ResolvedTarget {
        ResolvedTarget {
            id: provider.as_str().to_owned(),
            provider,
            profile: None,
            model: None,
            roles: vec![String::from("review")],
        }
    }

    #[test]
    fn retries_by_role_but_never_swaps_an_explicit_target() {
        let by_role = retry_request(&request(Some("codex"), Some("review")));
        assert_eq!(
            by_role.map(|r| (r.target, r.role)),
            Some((None, Some(String::from("review"))))
        );
        assert!(retry_request(&request(None, None)).is_some());
        assert!(retry_request(&request(Some("codex"), None)).is_none());
    }

    #[test]
    fn retry_note_names_both_agents() {
        let note = retry_note(
            &target(ProviderId::Codex),
            "Usage limit, resets at 14:30",
            &target(ProviderId::Claude),
        );
        assert_eq!(
            note,
            "Codex hit its usage limit (Usage limit, resets at 14:30), so CresoEdit retried the task on Claude Code."
        );
    }
}
