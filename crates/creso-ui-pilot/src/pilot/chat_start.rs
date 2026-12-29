//! Which chat an agent start uses ([`creso_pilot::plan_chat_start`]).
//!
//! A provider entry whose chat ended with a usage limit continues that chat when it runs again
//! in the same run. When that chat was archived, it is restored first. When it cannot be
//! continued, a new chat starts with a prompt that names the interruption. The manual Retry
//! continues the failed run's chat the same way ([`super::retry`]).

use creso_agents::ProviderId;
use creso_kit::{App, Context};
use creso_pilot::{
    ChatStart, DEFAULT_WORKFLOW, NewChat, PilotSettings, StartFacts, TurnFacts, TurnVerdict,
    conflict_prompt, expand_prompt, judge_turn, limit_resume_prompt, plan_chat_start,
    with_gate_note,
};

use super::project::{CurrentRun, PilotProject};
use crate::automation::{self, Env, NextPrompt, TurnEnd};
use creso_chats_client::words::ChatError;

/// How the Pilot handles the end of the agent's turn. A usage limit keeps the chat, so the
/// provider continues it once the limit resets.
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

/// Which earlier chat a [`Resume`] continues.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ResumeOf {
    /// The failed run's chat of a manual Retry.
    Retry,
    /// The provider entry's chat that a usage limit interrupted in this run.
    UsageLimit,
}

/// Continuing an earlier chat.
pub(super) struct Resume {
    pub(super) of: ResumeOf,
    pub(super) issue: u64,
    pub(super) chat_id: String,
    pub(super) provider: ProviderId,
    pub(super) index: usize,
    pub(super) prompt: String,
    pub(super) env: Env,
    /// The run resolves a merge conflict.
    pub(super) conflict: bool,
}

impl Resume {
    /// `true` while `run` still waits for this chat to be continued.
    fn awaited_by(&self, run: &CurrentRun) -> bool {
        if run.issue.number != self.issue || run.chat_id.is_some() {
            return false;
        }
        match self.of {
            ResumeOf::Retry => run.last_failure.is_none(),
            ResumeOf::UsageLimit => {
                run.limited_chats.get(self.index).and_then(Option::as_deref)
                    == Some(self.chat_id.as_str())
            }
        }
    }
}

impl PilotProject {
    /// How the provider entry at `index` starts in the run of `issue`.
    pub(super) fn plan_start(&self, issue: u64, index: usize) -> Option<ChatStart<'_>> {
        let run = self.runs.get(&issue)?;
        Some(plan_chat_start(&StartFacts {
            limited_chat: run.limited_chats.get(index).and_then(Option::as_deref),
            last_failure: run.last_failure,
            interrupted: run.interrupted,
            retry_reason: run.retry.as_ref().map(|retry| retry.reason.as_str()),
        }))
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

    /// How to continue the chat a usage limit interrupted at the provider entry `start` (issue,
    /// index, provider). While the run resolves a merge conflict (`conflict`), the chat gets the
    /// conflict prompt.
    pub(super) fn limited_chat(
        &self,
        start: (u64, usize, ProviderId),
        chat_id: String,
        settings: &PilotSettings,
        conflict: bool,
    ) -> Option<Resume> {
        let (issue, index, provider) = start;
        let slot = self.runs.get(&issue)?.slot;
        let prompt = if conflict {
            self.with_prompt_context(issue, settings, conflict_prompt)
        } else {
            self.with_prompt_context(issue, settings, limit_resume_prompt)
        };
        let prompt = prompt?;
        tracing::info!(%chat_id, issue, "Creso Pilot continues the chat a usage limit interrupted");
        Some(Resume {
            of: ResumeOf::UsageLimit,
            issue,
            chat_id,
            provider,
            index,
            prompt,
            env: Env(self.run_env(settings, slot)),
            conflict,
        })
    }

    /// Sends the resume prompt; restores the chat first when it was archived. When it cannot be
    /// continued, a new chat starts.
    pub(super) fn send_resume(&mut self, resume: Resume, cx: &mut Context<'_, Self>) {
        self.agent_asked(resume.issue, resume.index);
        self.send_next(resume, cx, |pilot, resume, sent, cx| match sent {
            // Busy: its agent went on while the editor was closed. A second one must not work
            // next to it, so the run takes this turn over.
            Ok(()) | Err(ChatError::RunChatBusy) => pilot.resumed(resume, cx),
            Err(_)
                if automation::host(cx).is_some_and(|host| {
                    host.is_archived_chat(&pilot.project, &resume.chat_id, cx)
                }) =>
            {
                pilot.restore_and_resume(resume, cx);
            }
            Err(err) => {
                tracing::info!(%err, of = ?resume.of, "Creso Pilot cannot continue the earlier chat; starting a new one");
                let (issue, index) = (resume.issue, resume.index);
                match resume.of {
                    ResumeOf::UsageLimit => {
                        pilot.forget_chat(&resume);
                        pilot.start_entry((issue, index, resume.provider), resume.conflict, cx);
                    }
                    // It may still be continued by its own provider after a Stop.
                    ResumeOf::Retry => pilot.start_new_chat(issue, index, resume.conflict, cx),
                }
            }
        });
    }

    /// Sends the prompt of `resume` and calls `then` with whether that worked, unless the run
    /// does not wait for it any more.
    fn send_next(
        &self,
        resume: Resume,
        cx: &mut Context<'_, Self>,
        then: impl FnOnce(&mut Self, Resume, Result<(), ChatError>, &mut Context<'_, Self>) + 'static,
    ) {
        let next = NextPrompt {
            chat_id: resume.chat_id.clone(),
            provider: resume.provider,
            prompt: resume.prompt.clone(),
            env: resume.env.clone(),
        };
        let pilot = cx.weak_entity();
        let sent = move |sent, cx: &mut App| {
            let _ = pilot.update(cx, |pilot, cx| {
                if pilot.awaits(&resume) {
                    then(pilot, resume, sent, cx);
                }
            });
        };
        match automation::host(cx) {
            Some(host) => host.continue_chat(&self.project, next, Box::new(sent), cx),
            None => cx.defer(|cx| sent(Err(ChatError::RegistryUnavailable), cx)),
        }
    }

    /// `true` while the run still waits for the chat of `resume`.
    fn awaits(&self, resume: &Resume) -> bool {
        self.runs
            .get(&resume.issue)
            .is_some_and(|run| resume.awaited_by(run))
            && self.fleet.agent_running(resume.issue)
    }

    /// The earlier chat runs again: watch it.
    fn resumed(&mut self, resume: Resume, cx: &mut Context<'_, Self>) {
        if resume.of == ResumeOf::UsageLimit {
            // Kept again only when this turn also ends with a usage limit.
            self.forget_chat(&resume);
        }
        self.agent_started(
            resume.issue,
            resume.chat_id,
            resume.provider,
            resume.index,
            cx,
        );
    }

    /// The chat is not continued again in this run.
    fn forget_chat(&mut self, resume: &Resume) {
        let Some(run) = self.runs.get_mut(&resume.issue) else {
            return;
        };
        match resume.of {
            ResumeOf::Retry => {
                if let Some(retry) = run.retry.as_mut() {
                    retry.chat_id = None;
                }
            }
            ResumeOf::UsageLimit => {
                if let Some(slot) = run.limited_chats.get_mut(resume.index) {
                    *slot = None;
                }
            }
        }
    }

    /// Restores the archived earlier chat, then continues it. Stop during the restore leaves the
    /// restored chat alone.
    fn restore_and_resume(&self, resume: Resume, cx: &mut Context<'_, Self>) {
        let Some(host) = automation::host(cx) else {
            return;
        };
        tracing::info!(chat_id = %resume.chat_id, of = ?resume.of, "Creso Pilot restores an archived chat to continue it");
        let pilot = cx.weak_entity();
        let project = self.project.clone();
        let chat_id = resume.chat_id.clone();
        cx.defer(move |cx| {
            host.restore_chat(
                &project,
                &chat_id,
                Box::new(move |result, cx| {
                    let _ =
                        pilot.update(cx, |pilot, cx| pilot.on_chat_restored(resume, result, cx));
                }),
                cx,
            );
        });
    }

    fn on_chat_restored(
        &mut self,
        resume: Resume,
        result: Result<String, ChatError>,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.awaits(&resume) {
            return;
        }
        match result {
            Ok(_) => self.send_next(resume, cx, |pilot, resume, sent, cx| match sent {
                Ok(()) => pilot.resumed(resume, cx),
                Err(err) => pilot.not_resumed(&resume, &err, cx),
            }),
            Err(err) => self.not_resumed(&resume, &err, cx),
        }
    }

    /// The restored chat could not be continued: the run starts a new one.
    fn not_resumed(&mut self, resume: &Resume, err: &ChatError, cx: &mut Context<'_, Self>) {
        tracing::info!(%err, "Creso Pilot could not continue the restored chat; starting a new one");
        self.forget_chat(resume);
        // Started again within the same round: providers that failed stay skipped.
        let conflict = self
            .fleet
            .run(resume.issue)
            .is_some_and(|run| run.resolving_conflict);
        self.start_agent(resume.issue, resume.index.max(1), conflict, cx);
    }
}

#[cfg(test)]
mod tests;
