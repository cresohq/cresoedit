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
use crate::automation::{self, TurnEnd};
use creso_ui_agents::words::ChatError;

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
    pub(super) env: Vec<(String, String)>,
}

impl Resume {
    fn send(&self, project: &std::path::Path, cx: &mut App) -> Result<(), ChatError> {
        automation::required(cx)?.continue_chat(
            project,
            &self.chat_id,
            self.provider,
            &self.prompt,
            self.env.clone(),
            cx,
        )
    }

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

    /// Continues the chat a usage limit interrupted at provider entry `index`. Returns `true`
    /// when the agent was started that way (or the archived chat is being restored for it);
    /// `false` after the chat was found impossible to continue and dropped. While the run
    /// resolves a merge conflict (`conflict`), the chat gets the conflict prompt.
    pub(super) fn continue_limited_chat(
        &mut self,
        start: (u64, usize, ProviderId),
        chat_id: String,
        settings: &PilotSettings,
        conflict: bool,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let (issue, index, provider) = start;
        let Some(slot) = self.runs.get(&issue).map(|run| run.slot) else {
            return false;
        };
        let prompt = if conflict {
            self.with_prompt_context(issue, settings, conflict_prompt)
        } else {
            self.with_prompt_context(issue, settings, limit_resume_prompt)
        };
        let Some(prompt) = prompt else {
            return false;
        };
        tracing::info!(%chat_id, issue, "Creso Pilot continues the chat a usage limit interrupted");
        let resume = Resume {
            of: ResumeOf::UsageLimit,
            issue,
            chat_id,
            provider,
            index,
            prompt,
            env: self.run_env(settings, slot),
        };
        self.send_resume(resume, cx)
    }

    /// Sends the resume prompt; restores the chat first when it was archived. Returns `false`
    /// when it cannot be continued.
    pub(super) fn send_resume(&mut self, resume: Resume, cx: &mut Context<'_, Self>) -> bool {
        match resume.send(&self.project, cx) {
            Ok(()) => {
                self.resumed(resume, cx);
                true
            }
            Err(_)
                if automation::host(cx).is_some_and(|host| {
                    host.is_archived_chat(&self.project, &resume.chat_id, cx)
                }) =>
            {
                self.restore_and_resume(resume, cx);
                true
            }
            Err(err) => {
                tracing::info!(%err, of = ?resume.of, "Creso Pilot cannot continue the earlier chat; starting a new one");
                // A retry's chat may still be continued by its own provider after a Stop.
                if resume.of == ResumeOf::UsageLimit {
                    self.forget_chat(&resume);
                }
                false
            }
        }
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
                    // The callback may run inside the restore call: update the Pilot afterwards.
                    cx.defer(move |cx| {
                        let _ = pilot
                            .update(cx, |pilot, cx| pilot.on_chat_restored(resume, result, cx));
                    });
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
        let waiting = self
            .runs
            .get(&resume.issue)
            .is_some_and(|run| resume.awaited_by(run))
            && self
                .fleet
                .run(resume.issue)
                .is_some_and(|run| run.step.agent_running());
        if !waiting {
            return;
        }
        match result.and_then(|_| resume.send(&self.project, cx)) {
            Ok(()) => self.resumed(resume, cx),
            Err(err) => {
                tracing::info!(%err, "Creso Pilot could not continue the restored chat; starting a new one");
                self.forget_chat(&resume);
                // Started again within the same round: providers that failed stay skipped.
                let conflict = self
                    .fleet
                    .run(resume.issue)
                    .is_some_and(|run| run.resolving_conflict);
                self.start_agent(resume.issue, resume.index.max(1), conflict, cx);
            }
        }
    }
}
