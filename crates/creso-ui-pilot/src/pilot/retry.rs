//! Retrying failed issues.
//!
//! Retry queues a failed issue again, in front of the rest of the queue. When the Pilot takes it,
//! the worktree is rebuilt from the failed run's work and the agent continues the run's chat
//! with the request to finish the issue and report ([`creso_pilot::resume_prompt`]). When that
//! chat was archived, it is restored first ([`super::chat_start`]). When it cannot be continued (deleted, other provider
//! first), a new chat starts with the workflow and the failure reason
//! ([`creso_pilot::retry_prompt`]).

use std::collections::BTreeMap;

use creso_agents::ProviderId;
use creso_kit::Context;
use creso_pilot::{
    IssueResult, PilotSettings, ResumePoint, chat_title, resume_prompt, retryable_failures,
    worktree_path,
};

use super::chat_start::{Resume, ResumeOf};
use super::ops;
use super::project::PilotProject;
use crate::automation::{self, Env};

/// An issue that continues an earlier run when the Pilot takes it next: a failed issue queued
/// again, or a stopped run. Saved in `resume.json`, so it survives a restart.
pub(crate) type RetryRequest = ResumePoint;

impl PilotProject {
    /// Failed issues that can be retried now: newest result failed, and not running, queued,
    /// or retried already.
    pub(crate) fn retryable(&self) -> Vec<&IssueResult> {
        retryable_failures(&self.results)
            .into_iter()
            .filter(|result| {
                !self.runs.contains_key(&result.issue)
                    && !self.retries.contains_key(&result.issue)
                    && !self.queue.iter().any(|e| e.issue.number == result.issue)
            })
            .collect()
    }

    /// Queues the given failed issues again (all retryable ones for `None`).
    pub(crate) fn retry_issues(&mut self, only: Option<u64>, cx: &mut Context<'_, Self>) {
        let Some(gh) = self.gh(cx) else {
            self.error = Some(String::from(tr!("pilot.shared.the_github_cli_gh_is_not")));
            self.changed(cx);
            return;
        };
        let requests: Vec<(u64, RetryRequest)> = self
            .retryable()
            .into_iter()
            .filter(|result| only.is_none_or(|issue| issue == result.issue))
            .map(|result| {
                (
                    result.issue,
                    RetryRequest {
                        // Results saved before chats were recorded: the chat that ran in the
                        // issue's worktree.
                        chat_id: result.chat_id.clone().or_else(|| {
                            let worktree = worktree_path(&self.store.worktrees_dir(), result.issue);
                            let title = chat_title(result.issue, &result.title);
                            automation::host(cx).and_then(|host| {
                                host.newest_chat(&self.project, &worktree, &title, cx)
                            })
                        }),
                        reason: result.detail.clone(),
                    },
                )
            })
            .collect();
        if requests.is_empty() {
            return;
        }
        let numbers: Vec<u64> = requests.iter().map(|(issue, _)| *issue).collect();
        self.retries.extend(requests);
        self.save_retries(cx);
        let pickup = self
            .settings
            .as_ref()
            .map_or_else(String::new, |s| s.pickup_label().to_owned());
        let task = cx.background_executor().spawn(async move {
            numbers
                .into_iter()
                .filter_map(|issue| {
                    ops::requeue_failed(&gh, issue, &pickup)
                        .err()
                        .map(|err| (issue, err))
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let failed = task.await;
            let _ = this.update(cx, |pilot, cx| {
                let dropped = !failed.is_empty();
                for (issue, err) in failed {
                    tracing::warn!(%err, issue, "Creso Pilot could not queue an issue again");
                    pilot.retries.remove(&issue);
                    pilot.error = Some(err);
                }
                if dropped {
                    pilot.save_retries(cx);
                }
                pilot.refresh_queue(cx);
                pilot.changed(cx);
            });
        })
        .detach();
        self.changed(cx);
    }

    /// Saves `retries` in the background (coalesced: the newest map lands last).
    pub(super) fn save_retries(&mut self, cx: &Context<'_, Self>) {
        if let Some(points) = self.retries_saves.enqueue(self.retries.clone()) {
            self.start_retries_save(points, cx);
        }
    }

    fn start_retries_save(&mut self, points: BTreeMap<u64, RetryRequest>, cx: &Context<'_, Self>) {
        let store = self.store.clone();
        let task = cx
            .background_executor()
            .spawn(async move { store.save_resume_points(&points) });
        self.retries_save = Some(cx.spawn(async move |this, cx| {
            let saved = task.await;
            let _ = this.update(cx, |pilot, cx| {
                if let Err(err) = saved {
                    tracing::warn!(%err, "Could not save the Pilot resume points");
                }
                match pilot.retries_saves.finish() {
                    Some(next) => pilot.start_retries_save(next, cx),
                    None => pilot.retries_save = None,
                }
            });
        }));
    }

    /// How to continue the failed run's chat when this is the first start of a retry and the
    /// chat's provider is the one picked by `start` (issue, index, provider).
    pub(super) fn failed_chat(
        &self,
        start: (u64, usize, ProviderId),
        settings: &PilotSettings,
    ) -> Option<Resume> {
        let (issue, index, provider) = start;
        let run = self.runs.get(&issue)?;
        // A provider of this round already failed: the next one starts a new chat.
        if run.chat_id.is_some() || run.last_failure.is_some() {
            return None;
        }
        let retry = run.retry.as_ref()?;
        let chat_id = retry.chat_id.clone()?;
        // The chat hit a usage limit in this run: its own provider continues it.
        let mut limited = run.limited_chats.iter().flatten();
        if limited.any(|limited| *limited == chat_id) {
            return None;
        }
        let prompt =
            self.with_prompt_context(issue, settings, |ctx| resume_prompt(&retry.reason, ctx))?;
        Some(Resume {
            of: ResumeOf::Retry,
            issue,
            chat_id,
            provider,
            index,
            prompt,
            env: Env(self.run_env(settings, run.slot)),
            conflict: false,
        })
    }
}
