//! One retry on the next ready target after a subagent hits its usage limit mid-run.

use std::time::Duration;

use creso_core::agent_delegation::AgentDelegationSettings;
use tracing::info;

use super::book::RunFallback;
use super::card::retarget_launch;
use super::host::{DelegationHost, DelegationSession, Timer};
use super::knowledge::target_problems;
use super::permission::clear_routed;
use super::start::{NewRun, delegating_parent, launch_spec, spawn_run};
use super::targets;
use crate::creso_mcp::delegation::{
    DelegateRequest, DelegationStatus, ResolvedTarget, SelectionContext, select_target,
    skip_message,
};
use crate::is_usage_limit_error;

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

/// Decides how run `run_id` goes on after its agent ended with `status` and `error`. A
/// usage limit retries the task once on the next ready target with the same role; without
/// one, the run ends as skipped. Other endings stay as they are.
pub(super) fn after_failure<H: DelegationHost>(
    host: &mut H,
    run_id: u64,
    status: DelegationStatus,
    error: Option<String>,
) -> AfterFailure {
    let retryable = host
        .book()
        .and_then(|book| book.run(run_id))
        .is_some_and(|run| run.fallback.retryable);
    let limited =
        status == DelegationStatus::Failed && error.as_deref().is_some_and(is_usage_limit_error);
    if !limited || !retryable {
        return AfterFailure::End(status, error);
    }
    match retry_on_next_target(host, run_id) {
        Ok(()) => AfterFailure::Retried,
        Err(reason) => AfterFailure::End(DelegationStatus::Skipped, Some(reason)),
    }
}

/// Starts run `run_id` again on the next ready target. Returns the skip reason otherwise.
fn retry_on_next_target<H: DelegationHost>(host: &mut H, run_id: u64) -> Result<(), String> {
    let Some(run) = host.book().and_then(|book| book.run(run_id)) else {
        return Err(String::from("The run already ended."));
    };
    let failed = run.target.clone();
    let project = run.project.clone();
    let chat_id = run.parent_chat_id.clone();
    let launch_call_id = run.launch_call_id.clone();
    let old_child = run.child;
    let mut tried = run.fallback.tried.clone();
    let original = run.fallback.request.clone();
    let problems = target_problems(host.knowledge(), (host.now(), host.time()));
    let problem = problems
        .limit(&failed)
        .unwrap_or_else(|| String::from("usage limit"));
    let role = original.as_ref().and_then(|request| request.role.clone());
    let what = role
        .as_deref()
        .map_or_else(|| String::from("this task"), |role| format!("`{role}`"));
    let skip = || skip_message(&what, &[(&failed, problem.clone())], role.as_deref());
    let request = original.as_ref().and_then(retry_request).ok_or_else(skip)?;
    let settings = host
        .settings()
        .filter(|settings| AgentDelegationSettings::is_active(settings))
        .cloned()
        .ok_or_else(skip)?;
    let failed_with = |err: &dyn std::fmt::Debug| {
        info!(
            run_id,
            ?err,
            "Could not retry a delegated task with another agent"
        );
        skip()
    };
    let limit = Duration::from_secs(settings.timeout_secs());
    let parent = delegating_parent(host, &project, &chat_id).map_err(|err| failed_with(&err))?;
    let targets = targets(host, &settings);
    let known = |target: &ResolvedTarget| problems.of(target);
    let context = SelectionContext {
        chat_provider: Some(parent.provider),
        settings: &settings,
        problem: &known,
        tried: &tried,
    };
    let selection = select_target(&targets, &request, &context).map_err(|err| failed_with(&err))?;
    let next = selection.target.clone();
    let mut note = retry_note(&failed, &problem, &next);
    if let Some(extra) = selection.note {
        note.push(' ');
        note.push_str(&extra);
    }
    let spec =
        launch_spec(host, &project, &parent, &next, &request).map_err(|err| failed_with(&err))?;
    let new_run = NewRun {
        project: &project,
        chat_id: &chat_id,
        run_id,
        target: &next,
        request: &request,
        parent,
        card: Some(&launch_call_id),
    };
    let (child, _) = spawn_run(host, spec, new_run).map_err(|err| failed_with(&err))?;
    let agent = next.label();
    info!(run_id, child, agent = %agent, "Retrying delegated task after a usage limit");
    tried.push(next.id.clone());
    if let Some(run) = host.book_mut().run_mut(run_id) {
        run.child = child;
        run.target = next;
        run.limit = limit;
        run.first_message = 0;
        run.initial_tokens = 0;
        run.initial_cost = 0.0;
        run.fallback = RunFallback {
            request: None,
            tried,
            note: Some(note.clone()),
            retryable: true,
        };
    }
    // The retried target gets the full time limit.
    host.set_timer(Timer::Run(run_id), limit);
    if let Some(parent) = host.chat_mut(&project, &chat_id) {
        retarget_launch(parent.messages_mut(), &launch_call_id, &agent, &note);
        clear_routed(parent, old_child);
    }
    host.discard(old_child);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProviderId;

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
            effort: None,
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
