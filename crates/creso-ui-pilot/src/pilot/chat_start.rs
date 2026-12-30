//! Which chat an agent start uses ([`creso_pilot::plan_chat_start`]).
//!
//! Each issue run stays in one chat: fallback to another provider, account, model, or thinking
//! level, resuming after a usage limit, merge-conflict resolution, and manual Retry all continue
//! the run's existing chat in place. When that chat was archived, it is restored first. When it
//! cannot be continued, a new chat starts with the full workflow and takeover/interruption prompt.

use std::collections::BTreeMap;

use creso_kit::{App, Context};
use creso_pilot::{
    ChatStart, ContinueChat, DEFAULT_WORKFLOW, NewChat, PilotProvider, PilotSettings, StartFacts,
    TurnFacts, TurnVerdict, expand_prompt, judge_turn, plan_chat_start, with_gate_note,
};

use super::agent_run::Asked;
use super::project::PilotProject;
use crate::automation::{self, Env, NextPrompt, TurnEnd};
use creso_chats_client::words::ChatError;

/// How the Pilot handles the end of the agent's turn.
pub(super) fn turn_verdict(end: &TurnEnd) -> TurnVerdict {
    let error = end.error.as_ref().map(ToString::to_string);
    let facts = TurnFacts {
        ok: end.ok,
        error: error.as_deref(),
        final_text: &end.final_text,
        limited_until: end.limited_until,
    };
    judge_turn(&facts, &jiff::ZonedDateTime::now())
}

/// Continuing the run's existing chat with a selected provider entry.
pub(super) struct Resume {
    pub(super) issue: u64,
    pub(super) index: usize,
    pub(super) chat_id: String,
    pub(super) entry: PilotProvider,
    pub(super) initial_config: Option<BTreeMap<String, String>>,
    pub(super) prompt: String,
    pub(super) env: Env,
    /// The run resolves a merge conflict.
    pub(super) conflict: bool,
}

impl PilotProject {
    /// How the provider entry at `index` starts in the run of `issue`.
    pub(super) fn plan_start(
        &self,
        issue: u64,
        index: usize,
        conflict: bool,
        cx: &App,
    ) -> Option<ChatStart<'_>> {
        let run = self.runs.get(&issue)?;
        let existing_chat = run.chat_id.as_deref().or_else(|| {
            run.retry
                .as_ref()
                .and_then(|retry| retry.chat_id.as_deref())
        });
        let chat_is_empty = existing_chat.is_some_and(|chat_id| {
            automation::host(cx).is_some_and(|host| host.chat_is_empty(&self.project, chat_id, cx))
        });
        let same_entry = run.chat_id.is_some() && run.last_chat_entry == Some(index);
        Some(plan_chat_start(&StartFacts {
            existing_chat,
            chat_is_empty,
            same_entry,
            last_failure: run.last_failure,
            interrupted: run.interrupted,
            retry_reason: run.retry.as_ref().map(|retry| retry.reason.as_str()),
            conflict,
        }))
    }

    /// Builds the continuation plan when the run of `issue` has an existing chat to continue.
    pub(super) fn plan_continue(
        &self,
        issue: u64,
        index: usize,
        settings: &PilotSettings,
        conflict: bool,
        cx: &App,
    ) -> Option<Resume> {
        let (chat_id, kind) = match self.plan_start(issue, index, conflict, cx)? {
            ChatStart::Continue { chat_id, prompt } => (chat_id.to_owned(), prompt),
            ChatStart::New(_) => return None,
        };
        let run = self.runs.get(&issue)?;
        let entry = run.providers.get(index)?.clone();
        let slot = run.slot;
        let prompt = match kind {
            ContinueChat::Fresh(new) => self.new_chat_prompt(issue, new, settings),
            ContinueChat::Takeover { .. } | ContinueChat::Retry { .. } => {
                let prompt =
                    self.with_prompt_context(issue, settings, |ctx| kind.prompt(ctx, ""))?;
                with_gate_note(prompt, settings.checks_one_at_a_time)
            }
            ContinueChat::Conflict | ContinueChat::UsageLimit => {
                self.with_prompt_context(issue, settings, |ctx| kind.prompt(ctx, ""))?
            }
        };
        let initial_config = self.run_config(issue, &entry, settings, cx);
        tracing::info!(
            %chat_id,
            issue,
            provider = %entry.provider,
            ?kind,
            "Creso Pilot continues the issue's existing chat"
        );
        Some(Resume {
            issue,
            index,
            chat_id,
            entry,
            initial_config,
            prompt,
            env: Env(self.run_env(settings, slot)),
            conflict,
        })
    }

    /// First prompt of a new chat for the run of `issue`.
    pub(super) fn new_chat_prompt(
        &self,
        issue: u64,
        new: NewChat<'_>,
        settings: &PilotSettings,
    ) -> String {
        let workflow = self
            .with_prompt_context(issue, settings, |ctx| {
                expand_prompt(self.workflow.as_deref().unwrap_or(DEFAULT_WORKFLOW), ctx)
            })
            .unwrap_or_default();
        with_gate_note(new.prompt(&workflow), settings.checks_one_at_a_time)
    }

    /// Sends the continuation prompt; restores the chat first when it was archived. When it
    /// cannot be continued, a new chat starts.
    pub(super) fn send_resume(&mut self, resume: Resume, cx: &mut Context<'_, Self>) {
        let Some(asked) = self.agent_asked(resume.issue, resume.index) else {
            return;
        };
        self.send_next(asked, resume, cx, |pilot, asked, resume, sent, cx| {
            match sent {
                Ok(()) => pilot.resumed(resume, cx),
                // Busy: its agent went on while the editor was closed. A second one must not work
                // next to it, so the run takes this turn over under the chat's actual provider.
                Err(ChatError::RunChatBusy) => pilot.adopt_busy_chat(resume, cx),
                Err(ChatError::RunChatInactive)
                    if automation::host(cx).is_some_and(|host| {
                        host.is_archived_chat(&pilot.project, &resume.chat_id, cx)
                    }) =>
                {
                    pilot.restore_and_resume(asked, resume, cx);
                }
                Err(err) if automation::is_provider_error(&err) => {
                    // The picked provider could not run, not the chat: keep the chat for the next one.
                    pilot.start_failed(asked, resume.entry.provider, &err, cx);
                }
                Err(err) => {
                    tracing::info!(
                        %err,
                        chat_id = %resume.chat_id,
                        "Creso Pilot cannot continue the earlier chat; starting a new one"
                    );
                    pilot.forget_chat(resume.issue, &resume.chat_id);
                    pilot.start_new_chat(resume.issue, resume.index, resume.conflict, cx);
                }
            }
        });
    }

    /// Sends the prompt of `resume` and calls `then` with whether that worked, unless the run
    /// does not wait for it any more.
    fn send_next(
        &self,
        asked: Asked,
        resume: Resume,
        cx: &mut Context<'_, Self>,
        then: impl FnOnce(&mut Self, Asked, Resume, Result<(), ChatError>, &mut Context<'_, Self>)
        + 'static,
    ) {
        let next = NextPrompt {
            chat_id: resume.chat_id.clone(),
            provider: resume.entry.provider,
            profile_id: resume.entry.profile_id.clone(),
            model: resume.entry.model.clone(),
            initial_config: resume.initial_config.clone(),
            prompt: resume.prompt.clone(),
            env: resume.env.clone(),
        };
        let pilot = cx.weak_entity();
        let project = self.project.clone();
        let chat_id = resume.chat_id.clone();
        let sent = move |sent: Result<(), ChatError>, cx: &mut App| {
            let started = sent.is_ok();
            let taken = pilot.update(cx, |pilot, cx| {
                let waits = pilot.waits_for_agent(asked);
                if waits {
                    then(pilot, asked, resume, sent, cx);
                }
                waits
            });
            // The run was stopped while the prompt was on its way: stop the turn we just started.
            if started
                && !taken.unwrap_or_default()
                && let Some(host) = automation::host(cx)
            {
                host.stop_chat(&project, &chat_id, cx);
            }
        };
        match automation::host(cx) {
            Some(host) => host.continue_chat(&self.project, next, Box::new(sent), cx),
            None => cx.defer(|cx| sent(Err(ChatError::RegistryUnavailable), cx)),
        }
    }

    /// The earlier chat runs again: watch it.
    fn resumed(&mut self, resume: Resume, cx: &mut Context<'_, Self>) {
        self.agent_started(
            resume.issue,
            resume.chat_id,
            resume.entry.provider,
            resume.index,
            cx,
        );
    }

    /// Takes over watching a chat whose agent was already working (e.g. a left-behind run),
    /// attributing the turn to the chat's actual provider so failures never mark the wrong one.
    fn adopt_busy_chat(&mut self, resume: Resume, cx: &mut Context<'_, Self>) {
        let actual = automation::host(cx)
            .and_then(|host| host.chat_provider(&self.project, &resume.chat_id, cx));
        let provider = actual.unwrap_or(resume.entry.provider);
        let index = if provider == resume.entry.provider {
            resume.index
        } else {
            self.runs
                .get(&resume.issue)
                .and_then(|run| run.providers.iter().position(|e| e.provider == provider))
                .unwrap_or(resume.index)
        };
        self.agent_started(resume.issue, resume.chat_id, provider, index, cx);
    }

    /// The chat is gone or unusable and must not be tried again in this run.
    fn forget_chat(&mut self, issue: u64, chat_id: &str) {
        let Some(run) = self.runs.get_mut(&issue) else {
            return;
        };
        if run.chat_id.as_deref() == Some(chat_id) {
            run.chat_id = None;
            run.last_chat_entry = None;
        }
        if let Some(retry) = run.retry.as_mut()
            && retry.chat_id.as_deref() == Some(chat_id)
        {
            retry.chat_id = None;
        }
    }

    /// Restores the archived earlier chat, then continues it. Stop during the restore leaves the
    /// restored chat alone.
    fn restore_and_resume(&self, asked: Asked, resume: Resume, cx: &mut Context<'_, Self>) {
        let Some(host) = automation::host(cx) else {
            return;
        };
        tracing::info!(chat_id = %resume.chat_id, "Creso Pilot restores an archived chat to continue it");
        let pilot = cx.weak_entity();
        let project = self.project.clone();
        let chat_id = resume.chat_id.clone();
        cx.defer(move |cx| {
            host.restore_chat(
                &project,
                &chat_id,
                Box::new(move |result, cx| {
                    let _ = pilot.update(cx, |pilot, cx| {
                        pilot.on_chat_restored(asked, resume, result, cx);
                    });
                }),
                cx,
            );
        });
    }

    fn on_chat_restored(
        &mut self,
        asked: Asked,
        resume: Resume,
        result: Result<String, ChatError>,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.waits_for_agent(asked) {
            return;
        }
        match result {
            Ok(_) => self.send_next(
                asked,
                resume,
                cx,
                |pilot, asked, resume, sent, cx| match sent {
                    Ok(()) => pilot.resumed(resume, cx),
                    Err(ChatError::RunChatBusy) => pilot.adopt_busy_chat(resume, cx),
                    Err(err) if automation::is_provider_error(&err) => {
                        pilot.start_failed(asked, resume.entry.provider, &err, cx);
                    }
                    Err(err) => pilot.not_resumed(&resume, &err, cx),
                },
            ),
            Err(err) => self.not_resumed(&resume, &err, cx),
        }
    }

    /// The restored chat could not be continued: the run starts a new one.
    fn not_resumed(&mut self, resume: &Resume, err: &ChatError, cx: &mut Context<'_, Self>) {
        tracing::info!(
            %err,
            chat_id = %resume.chat_id,
            "Creso Pilot could not continue the restored chat; starting a new one"
        );
        self.forget_chat(resume.issue, &resume.chat_id);
        self.start_new_chat(resume.issue, resume.index, resume.conflict, cx);
    }
}

#[cfg(test)]
mod tests;
