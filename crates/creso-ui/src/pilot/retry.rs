//! Retrying failed issues.
//!
//! Retry queues a failed issue again, in front of the rest of the queue. When the Pilot takes it,
//! the worktree is rebuilt from the failed run's work and the agent continues the run's chat
//! with the request to finish the issue and report ([`creso_pilot::resume_prompt`]). When that
//! chat was archived, it is restored first. When it cannot be continued (deleted, other provider
//! first), a new chat starts with the workflow and the failure reason
//! ([`creso_pilot::retry_prompt`]).

use creso_agents::ProviderId;
use creso_pilot::{
    IssueResult, PilotSettings, PilotState, RunPhase, chat_title, resume_prompt,
    retryable_failures, worktree_path,
};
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
                            let title = chat_title(result.issue, &result.title);
                            AgentRegistry::newest_chat_in(&self.project, &worktree, &title, cx)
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
        let issue = run.issue.number;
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
        let resume = Resume {
            issue,
            chat_id,
            provider,
            index,
            prompt,
            env: settings.run_env(&self.project.to_string_lossy()),
        };
        match resume.send(&self.project, cx) {
            Ok(()) => {
                self.agent_started(resume.chat_id, provider, index, cx);
                true
            }
            Err(_) if AgentRegistry::is_archived_chat(&self.project, &resume.chat_id, cx) => {
                self.restore_and_resume(resume, cx);
                true
            }
            Err(err) => {
                tracing::info!(%err, "Creso Pilot starts a new chat for the retried issue");
                false
            }
        }
    }

    /// Restores the archived chat of the failed run, then continues it. Stop during the restore
    /// leaves the restored chat alone.
    fn restore_and_resume(&self, resume: Resume, cx: &mut Context<'_, Self>) {
        tracing::info!(chat_id = %resume.chat_id, "Creso Pilot restores the archived chat of the retried issue");
        let pilot = cx.weak_entity();
        let project = self.project.clone();
        let chat_id = resume.chat_id.clone();
        cx.defer(move |cx| {
            AgentRegistry::restore_archived_chat(&project, &chat_id, cx, move |result, cx| {
                // The callback may run inside the restore call: update the Pilot afterwards.
                cx.defer(move |cx| {
                    let _ =
                        pilot.update(cx, |pilot, cx| pilot.on_chat_restored(resume, result, cx));
                });
            });
        });
    }

    fn on_chat_restored(
        &mut self,
        resume: Resume,
        result: Result<String, String>,
        cx: &mut Context<'_, Self>,
    ) {
        let waiting = self.current.as_ref().is_some_and(|run| {
            run.issue.number == resume.issue && run.chat_id.is_none() && run.last_failure.is_none()
        }) && matches!(
            self.state,
            PilotState::Working {
                phase: RunPhase::Working,
                ..
            }
        );
        if !waiting {
            return;
        }
        match result.and_then(|_| resume.send(&self.project, cx)) {
            Ok(()) => self.agent_started(resume.chat_id, resume.provider, resume.index, cx),
            Err(err) => {
                tracing::info!(%err, "Creso Pilot could not continue the restored chat; starting a new one");
                if let Some(retry) = self.current.as_mut().and_then(|run| run.retry.as_mut()) {
                    retry.chat_id = None;
                }
                self.start_agent(resume.index, cx);
            }
        }
    }
}

/// Continuing the failed run's chat.
struct Resume {
    issue: u64,
    chat_id: String,
    provider: ProviderId,
    index: usize,
    prompt: String,
    env: Vec<(String, String)>,
}

impl Resume {
    fn send(&self, project: &std::path::Path, cx: &mut gpui_kit::App) -> Result<(), String> {
        AgentRegistry::continue_unattended_chat(
            project,
            &self.chat_id,
            self.provider,
            &self.prompt,
            self.env.clone(),
            cx,
        )
    }
}
