//! Planned-message strip actions.

use creso_agents::{ContextAttachment, LocalSessionId};
use gpui_kit::{Context, Window};

use crate::agent_registry::AgentRegistry;
use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    pub(in crate::agent_panel) fn remove_scheduled_prompt(
        &self,
        local_id: LocalSessionId,
        id: u64,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        AgentRegistry::with_session_mut(&cwd, local_id, true, cx, |session| {
            session.scheduled_prompts.remove(id);
        });
        cx.notify();
    }

    pub(in crate::agent_panel) fn clear_scheduled_prompts(
        &self,
        local_id: LocalSessionId,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        AgentRegistry::with_session_mut(&cwd, local_id, true, cx, |session| {
            session.scheduled_prompts.clear();
        });
        cx.notify();
    }

    pub(in crate::agent_panel) fn send_scheduled_prompt_now(
        &self,
        local_id: LocalSessionId,
        id: u64,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        let Some(item) = AgentRegistry::with_session_mut(&cwd, local_id, true, cx, |session| {
            session.scheduled_prompts.remove(id)
        })
        .flatten() else {
            return;
        };
        self.dispatch_or_enqueue_prompt(local_id, item.text, item.attachments, window, cx);
    }

    fn dispatch_or_enqueue_prompt(
        &self,
        local_id: LocalSessionId,
        prompt: String,
        attachments: Vec<ContextAttachment>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        let is_busy = self
            .agent_session(local_id, cx)
            .is_some_and(|session| session.run_state.is_busy());
        if is_busy {
            AgentRegistry::with_session_mut(&cwd, local_id, true, cx, |session| {
                session.prompt_queue.enqueue(prompt, attachments);
            });
        } else if !self.dispatch_agent_prompt(local_id, &prompt, &attachments, cx) {
            AgentRegistry::with_session_mut(&cwd, local_id, true, cx, |session| {
                session.prompt_queue.enqueue(prompt, attachments);
            });
        }
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }
}
