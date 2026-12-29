//! Starting a run's agent and handling the end of its turn.
//!
//! The provider is picked by priority ([`creso_pilot::pick_provider`]): entries with the same
//! priority share the work by how many of the project's runs use them, a usage limit one run
//! hits blocks that account for every run ([`creso_pilot::SharedLimits`]).

use creso_agents::ProviderId;
use creso_core::clock::unix_secs;
use creso_kit::{App, Context};
use creso_pilot::{
    ChatStart, FailureKind, FleetEvent, PilotProvider, PilotSettings, ProviderAvailability,
    ProviderBlock, ProviderPick, TurnVerdict, active_runs, chat_title, conflict_prompt, keeps_chat,
    pick_provider,
};

use super::project::PilotProject;
use crate::automation::{self, Env, NextPrompt, TurnEnd, UnattendedChat};
use creso_chats_client::words::ChatError;

/// What a run waits for: its provider entry gets a prompt.
#[derive(Debug, Clone, Copy)]
pub(super) struct Asked {
    issue: u64,
    index: usize,
    /// The run that asked; the issue may be picked again.
    generation: u64,
}

impl PilotProject {
    /// Starts the run's next provider. `from == 0` starts a new round (nothing tried yet);
    /// otherwise the providers that failed in this round are skipped. While the run resolves a
    /// merge conflict (`conflict`), every start gets the conflict prompt: a new chat, or the
    /// chat a usage limit interrupted.
    pub(super) fn start_agent(
        &mut self,
        issue: u64,
        from: usize,
        conflict: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if self.wait_for_clis(issue, from, conflict, cx) {
            return;
        }
        self.refresh_availability(issue, cx);
        let Some(index) = self.pick_entry(issue, from, unix_secs()) else {
            if self.runs.contains_key(&issue) {
                Self::defer_event(FleetEvent::NoProviderAvailable(issue), cx);
            }
            return;
        };
        let Some(entry) = self
            .runs
            .get(&issue)
            .and_then(|run| run.providers.get(index).cloned())
        else {
            return;
        };
        self.start_entry((issue, index, entry.provider), conflict, cx);
    }

    /// Starts the provider entry `start` (issue, index, provider) in an earlier chat, or in a
    /// new one when there is none to continue.
    pub(super) fn start_entry(
        &mut self,
        start: (u64, usize, ProviderId),
        conflict: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let (issue, index, _) = start;
        let settings = self.settings.clone().unwrap_or_default();
        let limited = match self.plan_start(issue, index) {
            Some(ChatStart::Continue(chat_id)) => Some(chat_id.to_owned()),
            _ => None,
        };
        let resume = limited
            .and_then(|chat_id| self.limited_chat(start, chat_id, &settings, conflict))
            // A retried run's chat is continued only for the implementation, not for a conflict.
            .or_else(|| {
                (!conflict)
                    .then(|| self.failed_chat(start, &settings))
                    .flatten()
            });
        match resume {
            Some(resume) => self.send_resume(resume, cx),
            None => self.start_new_chat(issue, index, conflict, cx),
        }
    }

    /// Starts the run's provider entry `index` in a new chat.
    pub(super) fn start_new_chat(
        &mut self,
        issue: u64,
        index: usize,
        conflict: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let settings = self.settings.clone().unwrap_or_default();
        let entry = self.runs.get(&issue);
        let Some(entry) = entry.and_then(|run| run.providers.get(index).cloned()) else {
            return;
        };
        let Some(ChatStart::New(new)) = self.plan_start(issue, index) else {
            return;
        };
        let prompt = if conflict {
            self.with_prompt_context(issue, &settings, conflict_prompt)
                .unwrap_or_default()
        } else {
            self.new_chat_prompt(issue, new, &settings)
        };
        let Some(run) = self.runs.get(&issue) else {
            return;
        };
        let initial_config = self.run_config(issue, &entry, &settings, cx);
        let chat = UnattendedChat {
            project: self.project.clone(),
            run_cwd: run.worktree.clone(),
            provider: entry.provider,
            profile_id: entry.profile_id.clone(),
            model: entry.model.clone(),
            initial_config,
            prompt,
            title: chat_title(issue, &run.issue.title),
            full_auto: true,
            env: Env(self.run_env(&settings, run.slot)),
        };
        let Some(asked) = self.agent_asked(issue, index) else {
            return;
        };
        let provider = entry.provider;
        let Some(host) = automation::host(cx) else {
            self.start_failed(asked, provider, &ChatError::RegistryUnavailable, cx);
            return;
        };
        let pilot = cx.weak_entity();
        let project = self.project.clone();
        host.start_chat(
            chat,
            Box::new(move |started, cx| {
                let chat_id = started.as_ref().ok().cloned();
                let taken = pilot.update(cx, |pilot, cx| {
                    let waits = pilot.waits_for_agent(asked);
                    match started {
                        _ if !waits => {}
                        Ok(chat_id) => pilot.agent_started(issue, chat_id, provider, index, cx),
                        Err(err) => pilot.start_failed(asked, provider, &err, cx),
                    }
                    waits
                });
                // The run was stopped meanwhile: nobody waits for this chat.
                if let Some(chat_id) = chat_id.filter(|_| !taken.unwrap_or_default()) {
                    host.stop_chat(&project, &chat_id, cx);
                }
            }),
            cx,
        );
    }

    /// The run asks the provider entry `index` to work. It counts as using the provider from now
    /// on, so runs that start at the same time share the providers.
    pub(super) fn agent_asked(&mut self, issue: u64, index: usize) -> Option<Asked> {
        let generation = self.fleet.run(issue)?.generation;
        let run = self.runs.get_mut(&issue)?;
        run.entry = run.providers.get(index).cloned();
        Some(Asked {
            issue,
            index,
            generation,
        })
    }

    /// `true` while the run still waits for what it `asked`.
    pub(super) fn waits_for_agent(&self, asked: Asked) -> bool {
        self.runs.contains_key(&asked.issue)
            && self
                .fleet
                .run(asked.issue)
                .is_some_and(|run| run.generation == asked.generation && run.step.agent_running())
    }

    /// The provider could not start a chat: the next one gets the run.
    fn start_failed(
        &mut self,
        asked: Asked,
        provider: ProviderId,
        err: &ChatError,
        cx: &Context<'_, Self>,
    ) {
        let Asked { issue, index, .. } = asked;
        tracing::warn!(%err, issue, %provider, "Creso Pilot could not start a provider");
        if let Some(run) = self.runs.get_mut(&issue) {
            if let Some(slot) = run.availability.get_mut(index) {
                *slot = ProviderAvailability::Unavailable;
            }
            if let Some(tried) = run.tried.get_mut(index) {
                *tried = true;
            }
            let kind = automation::start_failure(err);
            if let Some(block) = run.blocks.get_mut(index) {
                *block = Some(ProviderBlock::Failed(kind));
            }
            run.last_failure = Some((provider, kind));
            run.entry = None;
        }
        Self::defer_event(FleetEvent::ProviderFailed(issue), cx);
    }

    /// The provider entry the run of `issue` starts next, by priority, the other runs' use, and
    /// the project's shared usage limits.
    fn pick_entry(&mut self, issue: u64, from: usize, now: u64) -> Option<usize> {
        // Only runs whose agent works use their provider (not runs that wait to finish).
        let others: Vec<PilotProvider> = self
            .runs
            .iter()
            .filter(|(number, _)| **number != issue && self.fleet.agent_running(**number))
            .filter_map(|(_, run)| run.entry.clone())
            .collect();
        let run = self.runs.get_mut(&issue)?;
        if from == 0 {
            run.tried.iter_mut().for_each(|tried| *tried = false);
        }
        self.limits
            .apply(&run.providers, &mut run.availability, now);
        let active = active_runs(&run.providers, &others);
        pick_provider(&ProviderPick {
            providers: &run.providers,
            availability: &run.availability,
            active_runs: &active,
            tried: &run.tried,
            now,
        })
    }

    /// Watches the chat the run's agent now works in and tells the coordinator.
    pub(super) fn agent_started(
        &mut self,
        issue: u64,
        chat_id: String,
        provider: ProviderId,
        index: usize,
        cx: &mut Context<'_, Self>,
    ) {
        let pilot = cx.weak_entity();
        if let Some(host) = automation::host(cx) {
            host.watch_turn(
                &self.project,
                chat_id.clone(),
                Box::new(move |end, cx| {
                    let _ = pilot.update(cx, |pilot, cx| pilot.on_turn_end(issue, end, cx));
                }),
                cx,
            );
        }
        if let Some(run) = self.runs.get_mut(&issue) {
            run.chat_id = Some(chat_id);
            run.provider = Some(provider);
            run.entry = run.providers.get(index).cloned();
            run.turn_started_at = unix_secs();
            run.waiting_reason = None;
        }
        self.dispatch(FleetEvent::AgentStarted(issue, index), cx);
    }

    fn on_turn_end(&mut self, issue: u64, end: TurnEnd, cx: &mut Context<'_, Self>) {
        if end.cancelled {
            // The user stopped this run's chat by hand: give only this issue back.
            self.dispatch(FleetEvent::StopIssue(issue), cx);
            return;
        }
        let Some(index) = self.fleet.run(issue).map(|run| run.provider) else {
            return;
        };
        let retry_secs = self
            .settings
            .as_ref()
            .map_or(300, PilotSettings::retry_secs);
        let Some(run) = self.runs.get_mut(&issue) else {
            return;
        };
        // The quota windows showed the limit (not only the error text).
        let in_windows = end.limited_until.is_some();
        let TurnVerdict::Failed {
            kind,
            message,
            limited_until,
        } = super::chat_start::turn_verdict(&end)
        else {
            run.final_text = end.final_text;
            // The account works again: other runs may use it right away (only when this turn
            // began after the limit was seen). The run no longer uses its provider.
            if let Some(entry) = run.entry.take() {
                self.limits.clear_after_success(&entry, run.turn_started_at);
            }
            self.dispatch(FleetEvent::AgentFinished(issue), cx);
            return;
        };
        let chat_id = run.chat_id.take();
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
        if let Some(tried) = run.tried.get_mut(index) {
            *tried = true;
        }
        // A limit blocks the account for every run of the project until it resets.
        if kind == FailureKind::UsageLimit
            && let Some(entry) = run.providers.get(index)
        {
            let now = unix_secs();
            let until = limited_until.unwrap_or_else(|| now.saturating_add(retry_secs));
            if in_windows {
                self.limits.mark_limited_in_windows(entry, until, now);
            } else {
                self.limits.mark_limited(entry, until, now);
            }
        }
        run.entry = None;
        if let Some(provider) = run.provider {
            run.last_failure = Some((provider, kind));
            run.interrupted = Some((provider, kind));
        }
        tracing::info!(%message, ?kind, issue, "Creso Pilot provider failed; trying the next one");
        self.dispatch(FleetEvent::ProviderFailed(issue), cx);
    }

    /// Merging hit a conflict: the run's agent gets the conflict prompt in its chat and ends
    /// its turn when the branch is rebased and pushed again.
    pub(super) fn resolve_conflict(&mut self, issue: u64, cx: &mut Context<'_, Self>) {
        let settings = self.settings.clone().unwrap_or_default();
        let prompt = self.with_prompt_context(issue, &settings, conflict_prompt);
        let index = self.fleet.run(issue).map_or(0, |run| run.provider);
        let Some(slot) = self.runs.get(&issue).map(|run| run.slot) else {
            return;
        };
        let env = self.run_env(&settings, slot);
        let Some(asked) = self.agent_asked(issue, index) else {
            return;
        };
        let chat = self.runs.get(&issue);
        let chat = chat.and_then(|run| Some((prompt?, run.chat_id.clone()?, run.provider?)));
        let Some(((prompt, chat_id, provider), host)) = chat.zip(automation::host(cx)) else {
            self.conflict_not_sent(asked, &ChatError::RunChatInactive, cx);
            return;
        };
        let next = NextPrompt {
            chat_id: chat_id.clone(),
            provider,
            prompt,
            env: Env(env),
        };
        let pilot = cx.weak_entity();
        let sent = move |sent: Result<(), ChatError>, cx: &mut App| {
            let _ = pilot.update(cx, |pilot, cx| match sent {
                _ if !pilot.waits_for_agent(asked) => {}
                Ok(()) => {
                    tracing::info!(issue, %chat_id, "Creso Pilot asks the agent to resolve merge conflicts");
                    pilot.agent_started(issue, chat_id, provider, index, cx);
                }
                Err(err) => pilot.conflict_not_sent(asked, &err, cx),
            });
        };
        host.continue_chat(&self.project, next, Box::new(sent), cx);
    }

    fn conflict_not_sent(&mut self, asked: Asked, err: &ChatError, cx: &Context<'_, Self>) {
        let issue = asked.issue;
        tracing::warn!(%err, issue, "Creso Pilot could not send the conflict prompt");
        if let Some(run) = self.runs.get_mut(&issue) {
            if let Some(tried) = run.tried.get_mut(asked.index) {
                *tried = true;
            }
            run.entry = None;
        }
        Self::defer_event(FleetEvent::ProviderFailed(issue), cx);
    }
}
