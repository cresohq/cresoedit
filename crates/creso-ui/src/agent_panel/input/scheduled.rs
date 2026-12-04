//! Planned-message strip actions.

use creso_agents::LocalSessionId;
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
        if AgentRegistry::send_scheduled_prompt_now(&cwd, local_id, id, cx) {
            self.focus_agent_prompt_input(window, cx);
            cx.notify();
        }
    }
}
