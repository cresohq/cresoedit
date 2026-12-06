//! Retrying failed issues.
//!
//! Retry queues a failed issue again, in front of the rest of the queue. When the Pilot takes it,
//! the worktree is rebuilt from the failed run's work and the agent continues the run's chat
//! with the request to finish the issue and report ([`creso_pilot::resume_prompt`]). When that
//! chat cannot be continued (gone, other provider first), a new chat starts with the workflow
//! and the failure reason ([`creso_pilot::retry_prompt`]).

use creso_agents::ProviderId;
use creso_pilot::{IssueResult, PilotSettings, resume_prompt, retryable_failures, worktree_path};
use gpui_kit::Context;

use super::ops;
use super::project::PilotProject;
use crate::agent_registry::AgentRegistry;

/// A failed issue queued again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RetryRequest {
    /// Chat of the failed run, continued when its provider is the first available one.
    pub(crate) chat_id: Option<String>,
    /// Why the run failed (told to the agent).
    pub(crate) reason: String,
}

impl PilotProject {
    /// Failed issues that can be retried now: newest result failed, and not running, queued,
    /// or retried already.
    pub(crate) fn retryable(&self) -> Vec<&IssueResult> {
        let current = self.current.as_ref().map(|run| run.issue.number);
        retryable_failures(&self.results)
            .into_iter()
            .filter(|result| {
                Some(result.issue) != current
                    && !self.retries.contains_key(&result.issue)
                    && !self.queue.iter().any(|e| e.issue.number == result.issue)
            })
            .collect()
    }

    /// Queues the given failed issues again (all retryable ones for `None`).
    pub(crate) fn retry_issues(&mut self, only: Option<u64>, cx: &mut Context<'_, Self>) {
        let Some(gh) = self.gh(cx) else {
            self.error = Some(String::from("The GitHub CLI (gh) is not ready."));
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
                            AgentRegistry::newest_chat_in(&self.project, &worktree, cx)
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
                for (issue, err) in failed {
                    tracing::warn!(%err, issue, "Creso Pilot could not queue an issue again");
                    pilot.retries.remove(&issue);
                    pilot.error = Some(err);
                }
                pilot.refresh_queue(cx);
                pilot.changed(cx);
            });
        })
        .detach();
        self.changed(cx);
    }

    /// Continues the failed run's chat when this is the first start of a retry and the chat's
    /// provider is the one picked. Returns `true` when the agent was started that way.
    pub(super) fn resume_failed_chat(
        &mut self,
        index: usize,
        provider: ProviderId,
        settings: &PilotSettings,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(run) = self.current.as_ref() else {
            return false;
        };
        // A provider of this round already failed: the next one starts a new chat.
        if run.chat_id.is_some() || run.last_failure.is_some() {
            return false;
        }
        let Some((chat_id, reason)) = run
            .retry
            .as_ref()
            .and_then(|retry| Some((retry.chat_id.clone()?, retry.reason.clone())))
        else {
            return false;
        };
        let Some(prompt) = self.with_prompt_context(settings, |ctx| resume_prompt(&reason, ctx))
        else {
            return false;
        };
        match AgentRegistry::continue_unattended_chat(
            &self.project,
            &chat_id,
            provider,
            &prompt,
            cx,
        ) {
            Ok(()) => {
                self.agent_started(chat_id, provider, index, cx);
                true
            }
            Err(err) => {
                tracing::info!(%err, "Creso Pilot starts a new chat for the retried issue");
                false
            }
        }
    }
}
