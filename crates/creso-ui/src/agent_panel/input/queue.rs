//! Queued prompt editing and automatic dispatch policy.

use std::collections::HashMap;

use creso_agents::{AgentRunState, ContextAttachment};
use gpui_kit::component::input::TextareaState;
use gpui_kit::{AppContext, Context, Entity, Window};

use crate::agent_panel::events::is_cancel_reason;
use crate::agent_panel::file_picker::FileMenuView;
use crate::agent_panel::inline_attachments::{
    build_input_content_from_attachments, extract_prompt_with_inline_attachments,
};
use crate::agent_panel::view::SessionViewUi;
use crate::agent_registry::AgentRegistry;
use crate::workspace::CresoWorkspace;

pub(crate) struct QueuedPromptEdit {
    pub(crate) id: u64,
    pub(in crate::agent_panel) input: Entity<TextareaState>,
    pub(in crate::agent_panel) inline_attachments: HashMap<String, ContextAttachment>,
    header_attachments: Vec<ContextAttachment>,
    pub(crate) resume_queue: bool,
    pub(in crate::agent_panel) file_menu: Entity<FileMenuView>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum QueueAction {
    ClearSendNow,
    Dispatch,
    Pause,
}

pub(crate) fn queue_action(
    state: AgentRunState,
    send_now: bool,
    stop_reason: Option<&str>,
) -> QueueAction {
    let reason = stop_reason.map(str::to_ascii_lowercase);
    if state == AgentRunState::Error || matches!(reason.as_deref(), Some("error" | "failed")) {
        QueueAction::ClearSendNow
    } else if send_now || !is_cancel_reason(stop_reason) {
        QueueAction::Dispatch
    } else {
        QueueAction::Pause
    }
}

impl SessionViewUi {
    /// Closes the queue editor if it edits `id`. Returns whether the editor had paused the
    /// queue, so the caller resumes it.
    pub(crate) fn discard_queue_edit(&mut self, id: u64) -> bool {
        self.queue_edit
            .take_if(|edit| edit.id == id)
            .is_some_and(|edit| edit.resume_queue)
    }
}

impl CresoWorkspace {
    pub(in crate::agent_panel) fn edit_queued_prompt(
        &self,
        local_id: u64,
        id: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(item) = self.agent_session_ref(local_id, cx).and_then(|session| {
            if session.ui.queue_edit.is_some() || session.state.send_now == Some(id) {
                return None;
            }
            session
                .state
                .prompt_queue
                .iter()
                .find(|item| item.id == id)
                .cloned()
        }) else {
            return;
        };
        let (content, inline_attachments, header_attachments) =
            self.update_agent_state(cx, |agents| {
                build_input_content_from_attachments(
                    &item.text,
                    &item.attachments,
                    &mut agents.inline_attachment_seq,
                )
            });
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 5));
        input.update(cx, |state, cx| {
            state.set_value(content, window, cx);
            state.focus(window, cx);
        });
        let panel = self.agent_panel.downgrade();
        let workspace = cx.weak_entity();
        let file_menu = cx.new(|cx| FileMenuView::new(&input, panel, workspace, window, cx));
        self.update_agent_ui(local_id, cx, |ui| {
            ui.queue_edit = Some(QueuedPromptEdit {
                id,
                input,
                inline_attachments,
                header_attachments,
                resume_queue: false,
                file_menu,
            });
        });
        cx.notify();
    }

    pub(in crate::agent_panel) fn finish_queued_prompt_edit(
        &mut self,
        local_id: u64,
        id: u64,
        save: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let extracted = self.agent_session_ref(local_id, cx).and_then(|session| {
            let edit = session
                .ui
                .queue_edit
                .as_ref()
                .filter(|edit| edit.id == id)?;
            if save {
                let content = edit.input.read(cx).content();
                let (text, attachments) = extract_prompt_with_inline_attachments(
                    &content,
                    &edit.inline_attachments,
                    &edit.header_attachments,
                );
                Some(Some((text, attachments)))
            } else {
                Some(None)
            }
        });
        let Some(maybe_save) = extracted else {
            return;
        };
        let cwd = self.bound_agent_cwd(cx);
        if let Some((text, attachments)) = maybe_save {
            let saved = AgentRegistry::with_session_mut(&cwd, local_id, true, cx, |s| {
                s.prompt_queue.edit(id, &text, attachments)
            })
            .unwrap_or(false);
            if !saved {
                self.set_error("Add a message or keep a file attachment before saving.");
                cx.notify();
                return;
            }
        }
        let resume = self
            .update_agent_ui(local_id, cx, |ui| ui.discard_queue_edit(id))
            .unwrap_or(false);
        if resume {
            AgentRegistry::dispatch_next_queued_prompt(&cwd, local_id, cx);
        }
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    pub(in crate::agent_panel) fn remove_queued_prompt(
        &self,
        local_id: u64,
        id: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        AgentRegistry::with_session_mut(&cwd, local_id, true, cx, |s| {
            s.remove_queued_prompt(id);
        });
        let resume = self
            .update_agent_ui(local_id, cx, |ui| ui.discard_queue_edit(id))
            .unwrap_or(false);
        if resume {
            AgentRegistry::dispatch_next_queued_prompt(&cwd, local_id, cx);
        }
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    pub(in crate::agent_panel) fn clear_queued_prompts(
        &self,
        local_id: u64,
        connecting_prompt_id: Option<u64>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        AgentRegistry::with_session_mut(&cwd, local_id, true, cx, |s| {
            if let Some(id) = connecting_prompt_id {
                s.prompt_queue.clear_except(id);
            } else {
                s.prompt_queue.clear();
            }
            s.send_now = s.send_now.filter(|id| Some(*id) == connecting_prompt_id);
        });
        self.update_agent_ui(local_id, cx, |ui| {
            ui.queue_edit = None;
        });
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    pub(in crate::agent_panel) fn send_queued_prompt_now(
        &mut self,
        local_id: u64,
        id: u64,
        cx: &mut Context<'_, Self>,
    ) {
        if self.agent_session_ref(local_id, cx).is_some_and(|session| {
            session
                .ui
                .queue_edit
                .as_ref()
                .is_some_and(|edit| edit.id == id)
        }) {
            return;
        }
        let cwd = self.bound_agent_cwd(cx);
        if let Err(err) = AgentRegistry::send_queued_prompt_now(&cwd, local_id, id, true, cx) {
            self.report_error(crate::user_error::ErrorDomain::Agent, &err);
        }
        cx.notify();
    }

    /// Sends a queued prompt into the running turn without stopping it.
    pub(in crate::agent_panel) fn steer_queued_prompt(
        &mut self,
        local_id: u64,
        id: u64,
        cx: &mut Context<'_, Self>,
    ) {
        if self
            .agent_session_ref(local_id, cx)
            .is_some_and(|session| session.ui.queue_edit.is_some())
        {
            return;
        }
        let cwd = self.bound_agent_cwd(cx);
        if let Err(err) = AgentRegistry::steer_queued_prompt(&cwd, local_id, id, cx) {
            self.report_error(crate::user_error::ErrorDomain::Agent, &err);
        }
        cx.notify();
    }

    /// Steers the prompt just queued from the composer; it stays queued when the agent cannot
    /// take it now.
    pub(in crate::agent_panel) fn steer_last_queued_prompt(
        &mut self,
        local_id: u64,
        cx: &mut Context<'_, Self>,
    ) {
        let last = self
            .agent_session_ref(local_id, cx)
            .and_then(|session| session.state.prompt_queue.iter().last().map(|item| item.id));
        let cwd = self.bound_agent_cwd(cx);
        if let Some(id) = last
            && let Err(err) = AgentRegistry::steer_queued_prompt(&cwd, local_id, id, cx)
        {
            self.report_error(crate::user_error::ErrorDomain::Agent, &err);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_send_now_resumes_queue_after_cancellation() {
        for reason in ["cancelled", "CANCELED", "Interrupted"] {
            assert_eq!(
                queue_action(AgentRunState::Idle, false, Some(reason)),
                QueueAction::Pause
            );
            assert_eq!(
                queue_action(AgentRunState::Idle, true, Some(reason)),
                QueueAction::Dispatch
            );
        }
        assert_eq!(
            queue_action(AgentRunState::Idle, false, Some("end_turn")),
            QueueAction::Dispatch
        );
        assert_eq!(
            queue_action(AgentRunState::Idle, false, None),
            QueueAction::Dispatch
        );
    }

    #[test]
    fn never_dispatches_a_queued_prompt_after_failure() {
        assert_eq!(
            queue_action(AgentRunState::Error, true, None),
            QueueAction::ClearSendNow
        );
        for reason in ["error", "FAILED"] {
            assert_eq!(
                queue_action(AgentRunState::Idle, true, Some(reason)),
                QueueAction::ClearSendNow
            );
        }
    }
}
