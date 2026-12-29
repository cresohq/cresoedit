//! Starting a run's agent and handling the end of its turn.
//!
//! The provider is picked by priority ([`creso_pilot::pick_provider`]): entries with the same
//! priority share the work by how many of the project's runs use them, a usage limit one run
//! hits blocks that account for every run ([`creso_pilot::SharedLimits`]).

use creso_agents::ProviderId;
use creso_core::clock::unix_secs;
use creso_kit::Context;
use creso_pilot::{
    ChatStart, FailureKind, FleetEvent, PilotProvider, PilotSettings, ProviderAvailability,
    ProviderBlock, ProviderPick, TurnVerdict, active_runs, chat_title, conflict_prompt, keeps_chat,
    pick_provider,
};

use super::project::PilotProject;
use crate::automation::{self, TurnEnd, UnattendedChat};
use creso_chats::words::ChatError;
use creso_chats_client::protocol::Env;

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
        let settings = self.settings.clone().unwrap_or_default();
        if let Some(ChatStart::Continue(chat_id)) = self.plan_start(issue, index) {
            let chat_id = chat_id.to_owned();
            let start = (issue, index, entry.provider);
            if self.continue_limited_chat(start, chat_id, &settings, conflict, cx) {
                return;
            }
        }
        // A retried run's chat is continued only for the implementation, not for a conflict.
        if !conflict && self.resume_failed_chat(issue, index, entry.provider, &settings, cx) {
            return;
        }
        // Planned again: a chat that could not be continued was dropped.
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
        match automation::required(cx).and_then(|host| host.start_chat(chat, cx)) {
            Ok(chat_id) => self.agent_started(issue, chat_id, entry.provider, index, cx),
            Err(err) => {
                tracing::warn!(%err, issue, provider = %entry.provider, "Creso Pilot could not start a provider");
                if let Some(run) = self.runs.get_mut(&issue) {
                    if let Some(slot) = run.availability.get_mut(index) {
                        *slot = ProviderAvailability::Unavailable;
                    }
                    if let Some(tried) = run.tried.get_mut(index) {
                        *tried = true;
                    }
                    let kind = automation::start_failure(&err);
                    if let Some(block) = run.blocks.get_mut(index) {
                        *block = Some(ProviderBlock::Failed(kind));
                    }
                    run.last_failure = Some((entry.provider, kind));
                }
                Self::defer_event(FleetEvent::ProviderFailed(issue), cx);
            }
        }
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
        let Some(run) = self.runs.get_mut(&issue) else {
            return;
        };
        let sent = match (prompt, run.chat_id.clone(), run.provider) {
            (Some(prompt), Some(chat_id), Some(provider)) => automation::required(cx)
                .and_then(|host| {
                    host.continue_chat(&self.project, &chat_id, provider, &prompt, env, cx)
                })
                .map(|()| (chat_id, provider)),
            _ => Err(ChatError::RunChatInactive),
        };
        match sent {
            Ok((chat_id, provider)) => {
                tracing::info!(issue, %chat_id, "Creso Pilot asks the agent to resolve merge conflicts");
                self.agent_started(issue, chat_id, provider, index, cx);
            }
            Err(err) => {
                tracing::warn!(%err, issue, "Creso Pilot could not send the conflict prompt");
                if let Some(tried) = run.tried.get_mut(index) {
                    *tried = true;
                }
                Self::defer_event(FleetEvent::ProviderFailed(issue), cx);
            }
        }
    }
}
