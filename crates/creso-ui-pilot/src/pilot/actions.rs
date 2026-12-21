//! Runs the coordinator's actions for one project: loading the queue and preparing issues
//! here; agents in [`super::agent_run`], finishing in [`super::finish_run`], retries in
//! [`super::retry_timer`].

use std::collections::BTreeMap;

use creso_pilot::{
    DESKTOP_NOTIFICATIONS, FleetAction, FleetEvent, PilotProvider, PilotSettings, PromptContext,
    ProviderAvailability, QueueEntry, QueueLoadFailure, RETAINED_REASON, StopReason, chat_title,
    config_with_thinking, issue_branch_name, queue_stop_reason, send_desktop_notification,
    worktree_path,
};
use gpui_kit::{App, Context};

use super::ModelCatalog;
use super::ops;
use super::prepare;
use super::project::{CurrentRun, PilotProject, now_secs};
use super::retry::RetryRequest;
use crate::automation;

impl PilotProject {
    pub(super) fn run_action(&mut self, action: FleetAction, cx: &mut Context<'_, Self>) {
        match action {
            FleetAction::LoadQueue => self.load_queue(true, cx),
            FleetAction::PrepareIssue { issue, slot } => self.prepare_issue(issue, slot, cx),
            FleetAction::StartAgent {
                issue,
                from,
                conflict,
            } => self.start_agent(issue, from, conflict, cx),
            FleetAction::FinishIssue(issue) => self.finish_issue(issue, cx),
            FleetAction::FailIssue(issue) => self.fail_issue(issue, cx),
            FleetAction::AbortIssue(issue) => self.abort_issue(issue, cx),
            FleetAction::ResolveConflict(issue) => self.resolve_conflict(issue, cx),
            FleetAction::ScheduleRetry(issue) => self.schedule_retry(issue, cx),
            FleetAction::CancelRetry(issue) => self.cancel_retry(issue, cx),
            FleetAction::ScheduleRefill => self.schedule_refill(cx),
            FleetAction::CancelRefill => self.cancel_refill(cx),
            FleetAction::NotifyQueueEmpty => {
                let reason = self
                    .stop_notice
                    .as_ref()
                    .map_or_else(|| String::from("The queue is empty."), ToString::to_string);
                self.notify(format!("{reason} Creso Pilot stopped."), cx);
            }
            FleetAction::NotifyNoProvider(issue) => {
                let reason = self
                    .runs
                    .get(&issue)
                    .and_then(|run| run.waiting_reason.as_ref())
                    .map_or_else(
                        || StopReason::NoProvider(Vec::new()).to_string(),
                        ToString::to_string,
                    );
                self.notify(reason, cx);
            }
        }
    }

    /// Loads the queue. With `pick`, the ready issues are handed to the coordinator (every such
    /// load ends in `QueueLoaded` or `QueueFailed`).
    pub(super) fn load_queue(&mut self, pick: bool, cx: &mut Context<'_, Self>) {
        // The run needs its providers' install state: probe while the issue is prepared.
        if pick && let Some(host) = automation::host(cx) {
            host.ensure_cli_detection(cx);
        }
        let Some(gh) = self.gh(cx) else {
            if pick {
                self.stop_notice = Some(StopReason::Failed(QueueLoadFailure::GhNotReady));
                Self::defer_event(FleetEvent::QueueFailed, cx);
            } else {
                self.error = Some(String::from("The GitHub CLI (gh) is not ready."));
            }
            return;
        };
        let label = self
            .settings
            .as_ref()
            .map_or_else(String::new, |s| s.pickup_label().to_owned());
        let repo = self.repo.clone();
        let base_setting = self.settings.as_ref().and_then(|s| s.base_branch.clone());
        let project = self.project.clone();
        self.queue_loading = true;
        let loaded_label = label.clone();
        let task = cx.background_executor().spawn(async move {
            let (queue, repo) = ops::load_queue(&gh, &label, repo)?;
            if pick && queue.iter().any(QueueEntry::is_ready) {
                let base = ops::base_branch(base_setting.as_deref(), Some(&repo));
                ops::check_base(&project, &base)?;
            }
            Ok((queue, repo))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |pilot, cx| {
                pilot.queue_loading = false;
                // The pickup label changed while this ran: load again with the new one.
                if pilot
                    .settings
                    .as_ref()
                    .map_or("", PilotSettings::pickup_label)
                    != loaded_label
                {
                    pilot.load_queue(pick, cx);
                    return;
                }
                // Only the load started by this Play explains why it stopped (not one that
                // finished after Stop or Pause, nor a refill while other issues run).
                let explains_play = pick && pilot.fleet.is_picking() && pilot.runs.is_empty();
                match result {
                    Ok((queue, repo)) => {
                        pilot.error = None;
                        let queue = super::fleet_view::queue_without_runs(
                            queue,
                            |issue| pilot.retries.contains_key(&issue),
                            |issue| pilot.runs.contains_key(&issue),
                        );
                        let ready: Vec<u64> = queue
                            .iter()
                            .filter(|entry| entry.is_ready())
                            .map(|entry| entry.issue.number)
                            .collect();
                        if explains_play {
                            let settings = pilot.settings.clone().unwrap_or_default();
                            pilot.stop_notice = queue_stop_reason(
                                Ok(&queue),
                                Some(&repo.name_with_owner),
                                &settings,
                            );
                        } else if pilot.queue != queue
                            || matches!(pilot.stop_notice, Some(StopReason::Failed(_)))
                        {
                            // The queue changed (or loads again): the old reason is stale.
                            pilot.stop_notice = None;
                        }
                        pilot.repo = Some(repo);
                        pilot.queue = queue;
                        pilot.queue_loaded_at = Some(now_secs());
                        if pick {
                            pilot.dispatch(FleetEvent::QueueLoaded(ready), cx);
                        } else {
                            pilot.changed(cx);
                        }
                    }
                    Err(failure) => {
                        tracing::warn!(%failure, "Creso Pilot could not load the queue");
                        if explains_play {
                            pilot.stop_notice = Some(StopReason::Failed(failure));
                        } else {
                            pilot.error = Some(failure.to_string());
                        }
                        if pick {
                            pilot.dispatch(FleetEvent::QueueFailed, cx);
                        } else {
                            pilot.changed(cx);
                        }
                    }
                }
            });
        })
        .detach();
    }

    fn prepare_issue(&mut self, number: u64, slot: u8, cx: &Context<'_, Self>) {
        let (Some(settings), Some(gh)) = (self.settings.clone(), self.gh(cx)) else {
            Self::defer_event(FleetEvent::PrepareFailed(number), cx);
            return;
        };
        let Some(issue) = self
            .queue
            .iter()
            .position(|entry| entry.issue.number == number)
            .map(|index| self.queue.remove(index).issue)
        else {
            Self::defer_event(FleetEvent::PrepareFailed(number), cx);
            return;
        };
        let base = ops::base_branch(settings.base_branch.as_deref(), self.repo.as_ref());
        let branch = issue_branch_name(number, &issue.title);
        let worktree = worktree_path(&self.store.worktrees_dir(), number);
        let providers = settings.providers_for(number);
        let retry = self.retries.remove(&number);
        let title = chat_title(number, &issue.title);
        let run = CurrentRun {
            issue,
            slot,
            base: base.clone(),
            branch: branch.clone(),
            worktree: worktree.clone(),
            started_at: now_secs(),
            availability: vec![ProviderAvailability::Available; providers.len()],
            blocks: vec![None; providers.len()],
            limited_chats: vec![None; providers.len()],
            tried: vec![false; providers.len()],
            waiting_reason: None,
            providers,
            chat_id: None,
            provider: None,
            entry: None,
            turn_started_at: 0,
            last_failure: None,
            interrupted: None,
            final_text: String::new(),
            prepare_error: None,
            fail_reason: None,
            retry: retry.clone(),
        };
        self.runs.insert(number, run);
        // Taken: saved again only when this run is stopped.
        if retry.is_some() {
            self.save_retries(cx);
        }
        let input = prepare::Prepare {
            gh,
            pickup: settings.pickup_label().to_owned(),
            checkout: prepare::Checkout {
                project: self.project.clone(),
                issue: number,
                base,
                branch,
                worktree,
                retry: retry.is_some(),
                chat_title: title,
            },
        };
        let store = self.store.clone();
        let gate_on = settings.checks_one_at_a_time;
        let task = cx.background_executor().spawn(async move {
            // The workflow file may have been edited since the last issue.
            if gate_on {
                install_gate_script();
            }
            (prepare::prepare_issue(&input), store.load_workflow())
        });
        cx.spawn(async move |this, cx| {
            let (result, workflow) = task.await;
            let _ = this.update(cx, |pilot, cx| {
                if let Ok(workflow) = workflow {
                    pilot.workflow = workflow;
                }
                match result {
                    Ok(prepared) => {
                        if let Some(run) = pilot.runs.get_mut(&number) {
                            run.branch = prepared.branch;
                            // Work an earlier run left: the agent is told to continue it.
                            if prepared.continues && run.retry.is_none() {
                                run.retry = Some(RetryRequest {
                                    chat_id: None,
                                    reason: String::from(RETAINED_REASON),
                                });
                            }
                        }
                        pilot.dispatch(FleetEvent::Prepared(number), cx);
                    }
                    Err(err) => {
                        tracing::warn!(%err, issue = number, "Creso Pilot could not prepare the issue");
                        if let Some(run) = pilot.runs.get_mut(&number) {
                            run.prepare_error = Some(err);
                        }
                        pilot.dispatch(FleetEvent::PrepareFailed(number), cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Start config with the run's thinking level (issue → provider entry); `None` keeps the
    /// workspace's preferred config. Uses only the cached CLI data.
    pub(super) fn run_config(
        &self,
        issue: u64,
        entry: &PilotProvider,
        settings: &PilotSettings,
        cx: &App,
    ) -> Option<BTreeMap<String, String>> {
        let known = ModelCatalog::thought_options(entry.provider, entry.model.as_deref(), cx);
        let thinking = settings.thinking_for(issue, entry, &known)?;
        tracing::info!(
            issue,
            provider = %entry.provider,
            option = %thinking.option,
            value = %thinking.value,
            "Creso Pilot runs with a thinking level"
        );
        let preferred = automation::host(cx).map_or_else(BTreeMap::new, |host| {
            host.preferred_config(&self.project, entry.provider, cx)
        });
        Some(config_with_thinking(preferred, Some(&thinking), &known))
    }

    /// Environment of a run in `slot`, with the checks gate while it is on. The gate script
    /// stays on disk between sessions and is refreshed whenever an issue is prepared.
    pub(super) fn run_env(&self, settings: &PilotSettings, slot: u8) -> Vec<(String, String)> {
        let script = creso_pilot::gate::script_path(&creso_core::paths::pilot_dir());
        settings.run_env_with_gate(&self.project.to_string_lossy(), slot, &script)
    }

    /// Calls `f` with the prompt placeholders of the run of `issue`.
    pub(super) fn with_prompt_context<R>(
        &self,
        issue: u64,
        settings: &PilotSettings,
        f: impl FnOnce(&PromptContext<'_>) -> R,
    ) -> Option<R> {
        let run = self.runs.get(&issue)?;
        let repo = self
            .repo
            .as_ref()
            .map_or("this repository", |r| r.name_with_owner.as_str());
        let worktree = run.worktree.to_string_lossy();
        Some(f(&PromptContext {
            issue_number: run.issue.number,
            issue_title: &run.issue.title,
            issue_url: &run.issue.url,
            repo,
            base_branch: &run.base,
            branch: &run.branch,
            worktree: &worktree,
            finish: settings.finish,
        }))
    }

    pub(super) fn notify(&self, body: String, cx: &App) {
        if !DESKTOP_NOTIFICATIONS || !self.settings.as_ref().is_some_and(|s| s.notifications) {
            return;
        }
        cx.background_executor()
            .spawn(async move { send_desktop_notification("Creso Pilot", &body) })
            .detach();
    }

    /// Sends an event after the current dispatch finished (actions may not re-enter it).
    pub(super) fn defer_event(event: FleetEvent, cx: &Context<'_, Self>) {
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |pilot, cx| pilot.dispatch(event, cx));
        })
        .detach();
    }
}

/// Writes the checks gate script for this binary (blocking; logged when it fails).
fn install_gate_script() {
    let installed = std::env::current_exe()
        .and_then(|exe| creso_pilot::gate::install_script(&creso_core::paths::pilot_dir(), &exe));
    if let Err(err) = installed {
        tracing::warn!(%err, "Creso Pilot could not write the checks gate script");
    }
}
