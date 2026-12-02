//! Connects hub event effects and review actions to the workspace.

use std::time::Instant;

use creso_agents::{AgentEvent, AgentRunState, ChatMessageRole, LocalSessionId, PlanDecision};
use gpui_kit::Context;

use super::{Effect, TurnOutcome, event_session_id, reduce_agent_event};
use crate::git_panel::AiCommitGenState;
use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    pub(in crate::agent_panel) fn apply_agent_event(
        &mut self,
        event: AgentEvent,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(local_id) = event_session_id(&event) {
            let fallback_cwd = (matches!(event, AgentEvent::PermissionRequested { .. })
                && self.agents.session(local_id).is_none())
            .then(|| self.active_agent_cwd());
            let mode_cwd = self
                .agents
                .session(local_id)
                .map(|session| session.state.cwd.clone())
                .or_else(|| fallback_cwd.clone())
                .unwrap_or_else(|| self.active_agent_cwd());
            let mode = self.agents.profiles.approval_mode_for_workspace(&mode_cwd);
            let session = self.agents.session_mut(local_id).map(|ui| &mut ui.state);
            let effect = reduce_agent_event(
                session,
                event,
                mode,
                fallback_cwd.as_deref(),
                Instant::now(),
            );
            self.apply_agent_effect(local_id, effect, cx);
        }
        cx.notify();
    }

    fn apply_agent_effect(
        &mut self,
        local_id: LocalSessionId,
        effect: Effect,
        cx: &mut Context<'_, Self>,
    ) {
        match effect {
            Effect::None => {}
            Effect::Connected => {
                self.persist_live_session(local_id, cx);
                self.dispatch_next_queued_prompt(local_id, cx);
            }
            Effect::TitleChanged => {
                let cwd = self.active_agent_cwd();
                if self
                    .agents
                    .session(local_id)
                    .is_some_and(|session| session.state.cwd == cwd)
                {
                    self.persist_live_session(local_id, cx);
                }
            }
            Effect::WaitForApproval => self.ensure_working_timer_running(cx),
            Effect::Approve {
                request_id,
                option_id,
            } => {
                let _ = self
                    .agents
                    .hub
                    .respond_permission(local_id, request_id, option_id);
            }
            Effect::AccountUpdated => {
                if let Some(session) = self.agents.session(local_id)
                    && let Some(profile_id) = session.state.profile_id.clone()
                {
                    let provider = session.state.provider;
                    let account_label = session.state.account_label.clone();
                    self.agents.profiles.update_account_hint(
                        provider,
                        Some(&profile_id),
                        account_label,
                    );
                }
            }
            Effect::TurnCompleted {
                stop_reason,
                outcome,
            } => {
                self.finish_commit_generation(local_id, outcome);
                self.persist_live_session(local_id, cx);
                // Plan execution takes priority over queued user prompts.
                if !self.dispatch_plan_continue_if_needed(local_id, cx) {
                    self.continue_prompt_queue(local_id, stop_reason.as_deref(), cx);
                }
            }
            Effect::Error(message) => {
                if self.ai_commit_gen.session_id() == Some(local_id) {
                    self.set_error(format!("Commit message agent failed: {message}"));
                    self.discard_ephemeral_session(local_id, cx);
                }
            }
            Effect::Exited => {
                if self.ai_commit_gen.session_id() == Some(local_id)
                    && self
                        .agents
                        .session(local_id)
                        .is_some_and(|ui| ui.state.ephemeral)
                {
                    self.set_error("Commit message agent exited before finishing.");
                    self.discard_ephemeral_session(local_id, cx);
                }
            }
        }
    }

    fn finish_commit_generation(&mut self, local_id: LocalSessionId, outcome: TurnOutcome) {
        if outcome == TurnOutcome::WaitingForPlan {
            return;
        }
        let mut close_ephemeral = outcome == TurnOutcome::CloseEphemeral;
        if self.ai_commit_gen.session_id() == Some(local_id) {
            let message = self.agents.session(local_id).and_then(|ui| {
                close_ephemeral |= ui.state.ephemeral;
                ui.state
                    .messages
                    .iter()
                    .rfind(|message| message.role == ChatMessageRole::Assistant)
                    .map(|message| sanitize_ai_commit_message(&message.text))
            });
            self.ai_commit_gen = AiCommitGenState::Idle;
            let target_repo = self.ai_commit_gen_repo.take();
            if let Some(message) = message.filter(|m| !m.is_empty()) {
                self.pending_ai_commit_text = Some((target_repo, message));
                self.set_info("AI commit message ready");
            } else {
                self.set_error("Agent returned an empty commit message.");
            }
        }
        if close_ephemeral {
            self.agents.hub.close_session(local_id);
            self.agents
                .sessions
                .retain(|session| session.state.local_id != local_id);
        }
    }

    /// Sends the user's approval decision back to the paused agent subprocess.
    pub(crate) fn respond_agent_permission(
        &mut self,
        local_id: LocalSessionId,
        request_id: String,
        option_id: String,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(session) = self.agents.session_mut(local_id) {
            session.state.pending_permission = None;
            session.state.run_state = AgentRunState::Working;
        }
        if let Err(err) = self
            .agents
            .hub
            .respond_permission(local_id, request_id, option_id)
        {
            self.report_error(crate::user_error::ErrorDomain::Agent, &err);
        }
        cx.notify();
    }

    /// Accepts or rejects a pending Cursor plan (`cursor/create_plan`).
    pub(crate) fn respond_agent_plan(
        &mut self,
        local_id: LocalSessionId,
        accepted: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(request_id) = self
            .agents
            .session(local_id)
            .and_then(|s| s.state.pending_plan.as_ref())
            .map(|p| p.request_id.clone())
        else {
            return;
        };
        let decision = if accepted {
            PlanDecision::Accepted
        } else {
            PlanDecision::Rejected
        };
        let start_continue_now = self.agents.session_mut(local_id).is_some_and(|session| {
            session
                .state
                .finish_plan_review(&request_id, decision, Instant::now())
        });
        if let Err(err) = self
            .agents
            .hub
            .respond_plan(local_id, request_id, accepted, None)
        {
            self.report_error(crate::user_error::ErrorDomain::Agent, &err);
        }
        if accepted {
            // Leave Plan mode so Cursor can execute the approved plan.
            let has_mode = self
                .agents
                .session(local_id)
                .is_some_and(|s| s.state.config_options.iter().any(|opt| opt.id == "mode"));
            if has_mode {
                if let Some(session) = self.agents.session_mut(local_id)
                    && let Some(opt) = session
                        .state
                        .config_options
                        .iter_mut()
                        .find(|opt| opt.id == "mode")
                {
                    opt.current_value = String::from("agent");
                }
                let _ = self.agents.hub.set_config_option(
                    local_id,
                    String::from("mode"),
                    String::from("agent"),
                );
            }
            if start_continue_now {
                let _ = self.dispatch_plan_continue_if_needed(local_id, cx);
            }
        } else {
            // Rejecting after the planning turn ended leaves the session idle; flush any prompts
            // that were queued while the plan bar was up.
            self.continue_prompt_queue(local_id, None, cx);
        }
        self.persist_live_session(local_id, cx);
        cx.notify();
    }

    /// After Accept on `cursor/create_plan`, Cursor finishes the planning turn and
    /// stops. Kick off execution with a continue prompt (same handoff other ACP
    /// clients use) once the session is idle again.
    fn dispatch_plan_continue_if_needed(
        &mut self,
        local_id: LocalSessionId,
        cx: &Context<'_, Self>,
    ) -> bool {
        let Some(session) = self.agents.session_mut(local_id) else {
            return false;
        };
        if !session.state.take_plan_continue() {
            return false;
        }
        self.dispatch_agent_prompt(local_id, PLAN_CONTINUE_PROMPT, &[], cx)
    }
}

/// Synthetic follow-up after the user accepts a Cursor plan. Without a new
/// `session/prompt`, the agent ends the turn at `create_plan` and never executes.
const PLAN_CONTINUE_PROMPT: &str = "The plan was approved. Continue executing it now toward completing the user's original request.";

/// Trims whitespace and removes an outer Markdown fence from a commit message.
fn sanitize_ai_commit_message(raw: &str) -> String {
    let mut text = raw.trim().to_owned();
    if let Some(rest) = text.strip_prefix("```") {
        text = rest
            .trim_start_matches(|c: char| c.is_ascii_alphanumeric())
            .trim_start_matches('\n')
            .to_owned();
        if let Some(idx) = text.rfind("```") {
            text.truncate(idx);
        }
    }
    text.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::sanitize_ai_commit_message;

    #[test]
    fn trims_commit_message_and_removes_a_markdown_fence() {
        assert_eq!(
            sanitize_ai_commit_message("  Keep chat state\n"),
            "Keep chat state"
        );
        assert_eq!(
            sanitize_ai_commit_message("```text\nKeep chat state\n\nExplain the transition\n```"),
            "Keep chat state\n\nExplain the transition"
        );
        assert_eq!(sanitize_ai_commit_message("```\n```"), "");
    }
}
