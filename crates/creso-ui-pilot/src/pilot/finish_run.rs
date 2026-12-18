//! Ending a run: finishing it (PR or merge), recording a failure, or giving the issue back.
//!
//! The coordinator lets only one run finish at a time. A merge conflict records nothing and
//! keeps the worktree: the agent gets one chance to resolve it ([`super::agent_run`]).

use creso_pilot::{FleetEvent, IssueResult, ManualTestOp, ResultKind};
use gpui_kit::Context;

use super::ops::{self, FinishOutcome};
use super::project::{PilotProject, now_secs};
use super::retry::RetryRequest;
use crate::automation;

impl PilotProject {
    pub(super) fn finish_issue(&mut self, issue: u64, cx: &mut Context<'_, Self>) {
        let Some(run) = self.runs.get(&issue).cloned() else {
            Self::defer_event(FleetEvent::Finished(issue), cx);
            return;
        };
        let Some(gh) = self.gh(cx) else {
            let project = self.project.clone();
            let branch = if run.retry.is_some() {
                ""
            } else {
                run.branch.as_str()
            }
            .to_owned();
            cx.background_executor()
                .spawn(async move { ops::cleanup(&project, &run.worktree, &branch) })
                .detach();
            self.error = Some(String::from("The GitHub CLI (gh) stopped working."));
            self.record_result(issue, None, None, cx);
            return;
        };
        let base = run.base.clone();
        let input = ops::Finish {
            project: self.project.clone(),
            gh,
            issue: run.issue,
            base: run.base,
            branch: run.branch,
            worktree: run.worktree,
            mode: self.settings.as_ref().map_or_default(|s| s.finish),
            merged_remote_branch: self
                .settings
                .as_ref()
                .map_or_default(|s| s.merged_remote_branch),
            final_text: run.final_text,
            provider: run.provider,
            chat_id: run.chat_id,
        };
        let task = cx
            .background_executor()
            .spawn(async move { ops::finish_issue(&input) });
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |pilot, cx| match outcome {
                FinishOutcome::Done(finished) => {
                    pilot.record_result(issue, Some(finished.result), finished.manual_test, cx);
                }
                FinishOutcome::MergeConflict => {
                    tracing::info!(issue, "Creso Pilot hit a merge conflict");
                    // Used when the agent's attempt also ends in a conflict.
                    if let Some(run) = pilot.runs.get_mut(&issue) {
                        run.fail_reason = Some(format!(
                            "Merging {base} needs a person: the agent could not resolve the conflicts."
                        ));
                    }
                    pilot.dispatch(FleetEvent::MergeConflict(issue), cx);
                }
            });
        })
        .detach();
    }

    /// Records a failure: preparing the issue failed, or merge conflicts remained after the
    /// agent's attempt (then the worktree is removed and the branch kept for a retry).
    pub(super) fn fail_issue(&self, issue: u64, cx: &Context<'_, Self>) {
        let Some(run) = self.runs.get(&issue).cloned() else {
            Self::defer_event(FleetEvent::Finished(issue), cx);
            return;
        };
        let prepared = run.prepare_error.is_none() && run.fail_reason.is_some();
        let reason = run
            .prepare_error
            .clone()
            .or_else(|| run.fail_reason.clone())
            .unwrap_or_else(|| String::from("The issue could not be prepared."));
        let gh = self.gh(cx);
        let result = IssueResult {
            issue,
            title: run.issue.title.clone(),
            kind: ResultKind::Failed,
            url: Some(run.issue.url.clone()),
            detail: reason.clone(),
            provider: run.provider.filter(|_| prepared),
            finished_at: now_secs(),
            // A retry continues the run's chat (or the chat of the retried run).
            chat_id: run
                .chat_id
                .clone()
                .or_else(|| run.retry.as_ref().and_then(|retry| retry.chat_id.clone())),
        };
        let project = self.project.clone();
        let task = cx.background_executor().spawn(async move {
            if let Some(gh) = gh {
                ops::mark_failed(&gh, issue, &reason);
            }
            if prepared {
                ops::cleanup(&project, &run.worktree, "");
            }
        });
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |pilot, cx| {
                pilot.record_result(issue, Some(result), None, cx);
            });
        })
        .detach();
    }

    /// Stores the result, appends manual test notes, notifies, and ends the run.
    fn record_result(
        &mut self,
        issue: u64,
        result: Option<IssueResult>,
        manual_test: Option<String>,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(run) = self.runs.remove(&issue)
            && let Some(chat_id) = run.chat_id.as_deref()
            && let Some(host) = automation::host(cx)
        {
            host.unwatch_turn(&self.project, chat_id, cx);
        }
        if let Some(section) = manual_test
            && let Some(result) = result.as_ref()
        {
            self.edit_manual_tests(
                ManualTestOp::Append {
                    section,
                    fallback_heading: format!("#{} {}", result.issue, result.title),
                },
                cx,
            );
        }
        if let Some(result) = result {
            self.notify(
                format!(
                    "#{} {} — {}",
                    result.issue,
                    result.title,
                    result.kind.label()
                ),
                cx,
            );
            let store = self.store.clone();
            let saved = result.clone();
            cx.background_executor()
                .spawn(async move {
                    if let Err(err) = store.append_result(saved) {
                        tracing::warn!(%err, "Could not save the Pilot result");
                    }
                })
                .detach();
            self.results.push(result);
            // Same limit as `results.json`, so archiving works on the same list in memory.
            let excess = self.results.len().saturating_sub(creso_pilot::MAX_RESULTS);
            self.results.drain(..excess);
            self.finished_count += 1;
        }
        self.dispatch(FleetEvent::Finished(issue), cx);
    }

    /// Gives the issue back and removes its worktree, then reports `Finished`.
    pub(super) fn abort_issue(&mut self, issue: u64, cx: &mut Context<'_, Self>) {
        let Some(run) = self.runs.get(&issue).cloned() else {
            Self::defer_event(FleetEvent::Finished(issue), cx);
            return;
        };
        if let Some(chat_id) = run.chat_id.as_deref()
            && let Some(host) = automation::host(cx)
        {
            host.unwatch_turn(&self.project, chat_id, cx);
            host.stop_chat(&self.project, chat_id, cx);
        }
        let gh = self.gh(cx);
        let project = self.project.clone();
        let pickup = self
            .settings
            .as_ref()
            .map_or_else(String::new, |s| s.pickup_label().to_owned());
        self.queue.insert(
            0,
            creso_pilot::QueueEntry {
                issue: run.issue.clone(),
                waiting_on: Vec::new(),
                needs: creso_pilot::other_platform(&run.issue, creso_pilot::Platform::current()),
            },
        );
        // A run whose agent already worked continues on the next Play: same chat, worktree and
        // branch kept (also an aborted retry).
        let resume = match run.retry.clone() {
            Some(mut retry) => {
                retry.chat_id = run.chat_id.clone().or(retry.chat_id);
                Some(retry)
            }
            None => run.chat_id.clone().map(|chat_id| RetryRequest {
                chat_id: Some(chat_id),
                reason: String::from("The run was stopped by the user."),
            }),
        };
        let keep = resume.is_some() || run.prepare_error.is_some();
        if let Some(resume) = resume {
            self.retries.insert(issue, resume);
        }
        let task = cx.background_executor().spawn(async move {
            ops::abort_issue(
                gh.as_ref(),
                &project,
                issue,
                &pickup,
                (!keep).then_some((run.worktree.as_path(), run.branch.as_str())),
            );
        });
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |pilot, cx| {
                pilot.runs.remove(&issue);
                pilot.dispatch(FleetEvent::Finished(issue), cx);
            });
        })
        .detach();
    }
}
