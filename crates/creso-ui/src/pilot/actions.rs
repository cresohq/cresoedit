//! Runs the state machine's actions for one project.

use std::collections::BTreeMap;
use std::time::Duration;

use creso_pilot::{
    ChatStart, FailureKind, IssueResult, ManualTestOp, PilotAction, PilotEvent, PilotProvider,
    PilotSettings, PilotState, PromptContext, ProviderAvailability, ProviderBlock, QueueEntry,
    QueueLoadFailure, ResultKind, StopReason, TurnVerdict, chat_title, classify_failure,
    config_with_thinking, first_available, issue_branch_name, keeps_chat, queue_stop_reason,
    retry_delay, send_desktop_notification, unavailable_providers, worktree_path,
};
use gpui_kit::{App, Context};

use super::models::ModelCatalog;
use super::ops;
use super::project::{CurrentRun, PilotProject, now_secs};
use super::retry::RetryRequest;
use crate::agent_registry::{AgentRegistry, SharedCliState, TurnEnd, UnattendedChat};
use crate::app_state::SharedAgentProfiles;

impl PilotProject {
    pub(super) fn run_action(&mut self, action: PilotAction, cx: &mut Context<'_, Self>) {
        match action {
            PilotAction::LoadQueue => self.load_queue(true, cx),
            PilotAction::PrepareIssue(issue) => self.prepare_issue(issue, cx),
            PilotAction::StartAgent { from, .. } => self.start_agent(from, cx),
            PilotAction::FinishIssue(_) => self.finish_issue(cx),
            PilotAction::FailIssue(_) => self.fail_prepared_issue(cx),
            PilotAction::AbortIssue(_) => self.abort_issue(cx),
            PilotAction::ScheduleRetry => self.schedule_retry(cx),
            PilotAction::CancelRetry => {
                self.retry_task = None;
                self.retry_at = None;
            }
            PilotAction::NotifyQueueEmpty => {
                let reason = self
                    .stop_notice
                    .as_ref()
                    .map_or_else(|| String::from("The queue is empty."), ToString::to_string);
                self.notify(format!("{reason} Creso Pilot stopped."), cx);
            }
            PilotAction::NotifyNoProvider => {
                let reason = self
                    .current
                    .as_ref()
                    .and_then(|run| run.waiting_reason.as_ref())
                    .map_or_else(
                        || StopReason::NoProvider(Vec::new()).to_string(),
                        ToString::to_string,
                    );
                self.notify(reason, cx);
            }
        }
    }

    /// Loads the queue. With `pick`, the next ready issue is handed to the state machine.
    pub(super) fn load_queue(&mut self, pick: bool, cx: &mut Context<'_, Self>) {
        let Some(gh) = self.gh(cx) else {
            if pick {
                self.stop_notice = Some(StopReason::Failed(QueueLoadFailure::GhNotReady));
                self.dispatch(PilotEvent::QueueFailed, cx);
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
                // finished after Stop or Pause).
                let explains_play = pick && pilot.state == PilotState::Picking;
                match result {
                    Ok((queue, repo)) => {
                        pilot.error = None;
                        let mut queue = queue;
                        // Retried issues go first (stable: the queue order stays otherwise).
                        queue.sort_by_key(|entry| !pilot.retries.contains_key(&entry.issue.number));
                        let next = queue
                            .iter()
                            .find(|entry| entry.is_ready())
                            .map(|entry| entry.issue.number);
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
                            pilot.dispatch(PilotEvent::QueueLoaded(next), cx);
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
                            pilot.dispatch(PilotEvent::QueueFailed, cx);
                        } else {
                            pilot.changed(cx);
                        }
                    }
                }
            });
        })
        .detach();
    }

    fn prepare_issue(&mut self, number: u64, cx: &Context<'_, Self>) {
        let (Some(settings), Some(gh)) = (self.settings.clone(), self.gh(cx)) else {
            Self::defer_event(PilotEvent::PrepareFailed, cx);
            return;
        };
        let Some(issue) = self
            .queue
            .iter()
            .position(|entry| entry.issue.number == number)
            .map(|index| self.queue.remove(index).issue)
        else {
            Self::defer_event(PilotEvent::PrepareFailed, cx);
            return;
        };
        let base = ops::base_branch(settings.base_branch.as_deref(), self.repo.as_ref());
        let branch = issue_branch_name(number, &issue.title);
        let worktree = worktree_path(&self.store.worktrees_dir(), number);
        let providers = settings.providers_for(number);
        let retry = self.retries.remove(&number);
        let title = chat_title(number, &issue.title);
        self.current = Some(CurrentRun {
            issue,
            base: base.clone(),
            branch: branch.clone(),
            worktree: worktree.clone(),
            started_at: now_secs(),
            availability: vec![ProviderAvailability::Available; providers.len()],
            blocks: vec![None; providers.len()],
            limited_chats: vec![None; providers.len()],
            waiting_reason: None,
            providers,
            chat_id: None,
            provider: None,
            last_failure: None,
            interrupted: None,
            final_text: String::new(),
            prepare_error: None,
            retry: retry.clone(),
        });
        let input = ops::Prepare {
            project: self.project.clone(),
            gh,
            issue: number,
            pickup: settings.pickup_label().to_owned(),
            base,
            branch,
            worktree,
            retry: retry.is_some(),
            chat_title: title,
        };
        let store = self.store.clone();
        let task = cx.background_executor().spawn(async move {
            // The workflow file may have been edited since the last issue.
            (ops::prepare_issue(&input), store.load_workflow())
        });
        cx.spawn(async move |this, cx| {
            let (result, workflow) = task.await;
            let _ = this.update(cx, |pilot, cx| {
                if let Ok(workflow) = workflow {
                    pilot.workflow = workflow;
                }
                match result {
                    Ok(branch) => {
                        if let Some(run) = pilot.current.as_mut() {
                            run.branch = branch;
                        }
                        pilot.dispatch(PilotEvent::Prepared, cx);
                    }
                    Err(err) => {
                        tracing::warn!(%err, issue = number, "Creso Pilot could not prepare the issue");
                        if let Some(run) = pilot.current.as_mut() {
                            run.prepare_error = Some(err);
                        }
                        pilot.dispatch(PilotEvent::PrepareFailed, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Starts the first usable provider at or after `from`.
    pub(super) fn start_agent(&mut self, from: usize, cx: &mut Context<'_, Self>) {
        let now = now_secs();
        self.refresh_availability(cx);
        let Some(run) = self.current.as_ref() else {
            return;
        };
        let Some(index) = first_available(&run.availability, from, now) else {
            Self::defer_event(PilotEvent::NoProviderAvailable, cx);
            return;
        };
        let Some(entry) = run.providers.get(index).cloned() else {
            return;
        };
        let settings = self.settings.clone().unwrap_or_default();
        if let Some(ChatStart::Continue(chat_id)) = self.plan_start(index) {
            let chat_id = chat_id.to_owned();
            if self.continue_limited_chat(index, entry.provider, chat_id, &settings, cx) {
                return;
            }
        }
        if self.resume_failed_chat(index, entry.provider, &settings, cx) {
            return;
        }
        // Planned again: a chat that could not be continued was dropped.
        let Some(ChatStart::New(new)) = self.plan_start(index) else {
            return;
        };
        let prompt = self.new_chat_prompt(new, &settings);
        let Some(run) = self.current.as_ref() else {
            return;
        };
        let initial_config = self.run_config(run.issue.number, &entry, &settings, cx);
        let chat = UnattendedChat {
            project: &self.project,
            run_cwd: run.worktree.clone(),
            provider: entry.provider,
            profile_id: entry.profile_id.as_deref(),
            model: entry.model.clone(),
            initial_config,
            prompt,
            title: chat_title(run.issue.number, &run.issue.title),
            full_auto: true,
            env: settings.run_env(&self.project.to_string_lossy()),
        };
        match AgentRegistry::create_unattended_chat(chat, cx) {
            Ok(created) => self.agent_started(created.chat_id, entry.provider, index, cx),
            Err(err) => {
                tracing::warn!(%err, provider = %entry.provider, "Creso Pilot could not start a provider");
                if let Some(run) = self.current.as_mut() {
                    if let Some(slot) = run.availability.get_mut(index) {
                        *slot = ProviderAvailability::Unavailable;
                    }
                    let kind = classify_failure(&err);
                    if let Some(block) = run.blocks.get_mut(index) {
                        *block = Some(ProviderBlock::Failed(kind));
                    }
                    run.last_failure = Some((entry.provider, kind));
                }
                Self::defer_event(PilotEvent::ProviderFailed, cx);
            }
        }
    }

    /// Start config with the run's thinking level (issue → provider entry); `None` keeps the
    /// workspace's preferred config. Uses only the cached CLI data.
    fn run_config(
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
        let preferred = AgentRegistry::preferred_config(&self.project, entry.provider, cx);
        Some(config_with_thinking(preferred, Some(&thinking), &known))
    }

    /// Marks providers that are disabled or not installed as unavailable for this round.
    fn refresh_availability(&mut self, cx: &App) {
        let profiles = cx.try_global::<SharedAgentProfiles>().map(|p| &p.config);
        let cli = cx.try_global::<SharedCliState>();
        let Some(run) = self.current.as_mut() else {
            return;
        };
        let slots = run.availability.iter_mut().zip(run.blocks.iter_mut());
        for (entry, (slot, block)) in run.providers.iter().zip(slots) {
            let reason = if !profiles.is_some_and(|p| p.is_provider_enabled(entry.provider)) {
                Some(ProviderBlock::Disabled)
            } else if !cli.is_some_and(|cli| cli.is_installed(entry.provider)) {
                Some(ProviderBlock::NotInstalled)
            } else {
                None
            };
            if reason.is_some() {
                *slot = ProviderAvailability::Unavailable;
                *block = reason;
            }
        }
    }

    /// Calls `f` with the prompt placeholders of the current run.
    pub(super) fn with_prompt_context<R>(
        &self,
        settings: &PilotSettings,
        f: impl FnOnce(&PromptContext<'_>) -> R,
    ) -> Option<R> {
        let run = self.current.as_ref()?;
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

    /// Watches the chat the agent now works in and tells the machine.
    pub(super) fn agent_started(
        &mut self,
        chat_id: String,
        provider: creso_agents::ProviderId,
        index: usize,
        cx: &mut Context<'_, Self>,
    ) {
        let pilot = cx.weak_entity();
        AgentRegistry::watch_pilot_turn_end(
            chat_id.clone(),
            move |end, cx| {
                let _ = pilot.update(cx, |pilot, cx| pilot.on_turn_end(end, cx));
            },
            cx,
        );
        if let Some(run) = self.current.as_mut() {
            run.chat_id = Some(chat_id);
            run.provider = Some(provider);
            run.waiting_reason = None;
        }
        self.dispatch(PilotEvent::AgentStarted(index), cx);
    }

    fn on_turn_end(&mut self, end: TurnEnd, cx: &mut Context<'_, Self>) {
        if end.cancelled {
            // The user stopped the Pilot's chat by hand: stop the Pilot, give the issue back.
            self.dispatch(PilotEvent::Stop, cx);
            return;
        }
        let Some(run) = self.current.as_mut() else {
            return;
        };
        let TurnVerdict::Failed {
            kind,
            message,
            limited_until,
        } = super::chat_start::turn_verdict(&end)
        else {
            run.final_text = end.final_text;
            self.dispatch(PilotEvent::AgentFinished, cx);
            return;
        };
        let chat_id = run.chat_id.take();
        // The failed provider may still be busy: stop it before the next one takes over.
        if let Some(chat_id) = chat_id.as_deref() {
            AgentRegistry::cancel_chat_turn(&self.project, chat_id, cx);
        }
        let creso_pilot::PilotState::Working {
            provider: index, ..
        } = self.state
        else {
            return;
        };
        // After a usage limit, the provider continues this chat when it runs again.
        if let Some(slot) = run.limited_chats.get_mut(index) {
            *slot = chat_id.filter(|_| keeps_chat(kind));
        }
        if let Some(slot) = run.availability.get_mut(index) {
            *slot = match (kind, limited_until) {
                (FailureKind::UsageLimit, Some(until)) => ProviderAvailability::LimitedUntil(until),
                _ => ProviderAvailability::Unavailable,
            };
        }
        if let Some(block) = run.blocks.get_mut(index) {
            *block = Some(ProviderBlock::Failed(kind));
        }
        if let Some(provider) = run.provider {
            run.last_failure = Some((provider, kind));
            run.interrupted = Some((provider, kind));
        }
        tracing::info!(%message, ?kind, "Creso Pilot provider failed; trying the next one");
        self.dispatch(PilotEvent::ProviderFailed, cx);
    }

    fn finish_issue(&mut self, cx: &mut Context<'_, Self>) {
        let Some(run) = self.current.clone() else {
            self.record_result(None, None, cx);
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
            self.record_result(None, None, cx);
            return;
        };
        let input = ops::Finish {
            project: self.project.clone(),
            gh,
            issue: run.issue,
            base: run.base,
            branch: run.branch,
            worktree: run.worktree,
            mode: self.settings.as_ref().map_or_default(|s| s.finish),
            final_text: run.final_text,
            provider: run.provider,
            chat_id: run.chat_id,
        };
        let task = cx
            .background_executor()
            .spawn(async move { ops::finish_issue(&input) });
        cx.spawn(async move |this, cx| {
            let finished = task.await;
            let _ = this.update(cx, |pilot, cx| {
                pilot.record_result(Some(finished.result), finished.manual_test, cx);
            });
        })
        .detach();
    }

    fn fail_prepared_issue(&mut self, cx: &mut Context<'_, Self>) {
        let Some(run) = self.current.clone() else {
            self.record_result(None, None, cx);
            return;
        };
        let reason = run
            .prepare_error
            .clone()
            .unwrap_or_else(|| String::from("The issue could not be prepared."));
        let gh = self.gh(cx);
        let project = self.project.clone();
        let result = IssueResult {
            issue: run.issue.number,
            title: run.issue.title.clone(),
            kind: ResultKind::Failed,
            url: Some(run.issue.url.clone()),
            detail: reason.clone(),
            provider: None,
            finished_at: now_secs(),
            // A retry that could not be prepared keeps the chat for the next retry.
            chat_id: run.retry.as_ref().and_then(|retry| retry.chat_id.clone()),
        };
        // A retry keeps the issue branch with the earlier run's commits.
        let branch = if run.retry.is_some() {
            String::new()
        } else {
            run.branch.clone()
        };
        let task = cx.background_executor().spawn(async move {
            if let Some(gh) = gh {
                ops::mark_failed(&gh, run.issue.number, &reason);
            }
            ops::cleanup(&project, &run.worktree, &branch);
        });
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |pilot, cx| pilot.record_result(Some(result), None, cx));
        })
        .detach();
    }

    /// Stores the result, appends manual test notes, notifies, and moves on.
    fn record_result(
        &mut self,
        result: Option<IssueResult>,
        manual_test: Option<String>,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(chat_id) = self.current.as_ref().and_then(|run| run.chat_id.clone()) {
            AgentRegistry::unwatch_turn_end(&chat_id, cx);
        }
        self.current = None;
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
        self.dispatch(PilotEvent::Finished, cx);
    }

    /// Gives the issue back and removes its worktree, then reports `Finished`.
    fn abort_issue(&mut self, cx: &mut Context<'_, Self>) {
        let Some(run) = self.current.clone() else {
            Self::defer_event(PilotEvent::Finished, cx);
            return;
        };
        if let Some(chat_id) = run.chat_id.as_deref() {
            AgentRegistry::unwatch_turn_end(chat_id, cx);
            AgentRegistry::cancel_chat_turn(&self.project, chat_id, cx);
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
        let keep = resume.is_some();
        if let Some(resume) = resume {
            self.retries.insert(run.issue.number, resume);
        }
        let task = cx.background_executor().spawn(async move {
            ops::abort_issue(
                gh.as_ref(),
                &project,
                run.issue.number,
                &pickup,
                (!keep).then_some((run.worktree.as_path(), run.branch.as_str())),
            );
        });
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |pilot, cx| {
                pilot.current = None;
                pilot.dispatch(PilotEvent::Finished, cx);
            });
        })
        .detach();
    }

    fn schedule_retry(&mut self, cx: &Context<'_, Self>) {
        let interval = self
            .settings
            .as_ref()
            .map_or(300, PilotSettings::retry_secs);
        let now = now_secs();
        let delay = self.current.as_ref().map_or_else(
            || Duration::from_secs(interval),
            |run| retry_delay(&run.availability, now, interval),
        );
        self.retry_at = Some(now + delay.as_secs());
        // A new round: providers that failed get another chance, known limits stay.
        if let Some(run) = self.current.as_mut() {
            let names: Vec<&str> = run
                .providers
                .iter()
                .map(|entry| entry.provider.display_name())
                .collect();
            run.waiting_reason = Some(StopReason::NoProvider(unavailable_providers(
                &names,
                &run.availability,
                &run.blocks,
                now,
            )));
            for (slot, block) in run.availability.iter_mut().zip(run.blocks.iter_mut()) {
                if *slot == ProviderAvailability::Unavailable {
                    *slot = ProviderAvailability::Available;
                    *block = None;
                }
            }
            run.last_failure = None;
        }
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |pilot, cx| {
                pilot.retry_task = None;
                pilot.dispatch(PilotEvent::RetryDue, cx);
            });
        });
        self.retry_task = Some(task);
    }

    fn notify(&self, body: String, cx: &App) {
        if !self.settings.as_ref().is_some_and(|s| s.notifications) {
            return;
        }
        cx.background_executor()
            .spawn(async move { send_desktop_notification("Creso Pilot", &body) })
            .detach();
    }

    /// Sends an event after the current dispatch finished (actions may not re-enter it).
    fn defer_event(event: PilotEvent, cx: &Context<'_, Self>) {
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |pilot, cx| pilot.dispatch(event, cx));
        })
        .detach();
    }
}
