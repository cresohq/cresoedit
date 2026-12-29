//! Window-side handlers for approval actions.

use creso_agents::LocalSessionId;
use creso_ui_agents::editor::AppChats as _;

use crate::{Chat, ChatContext};
use creso_chats::agent_registry::AgentRegistry;

impl Chat {
    /// Shows why a request to the running agent failed and redraws the panel.
    pub(super) fn finish_agent_request<E: std::fmt::Display>(
        &mut self,
        result: Result<(), E>,
        cx: &mut ChatContext<'_>,
    ) {
        if let Err(err) = result {
            self.report_error(&err);
        }
        cx.notify();
    }

    /// Sends the user's approval decision back to the paused agent subprocess.
    pub(crate) fn respond_agent_permission(
        &mut self,
        local_id: LocalSessionId,
        request_id: String,
        option_id: String,
        cx: &mut ChatContext<'_>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        let result = AgentRegistry::respond_permission(
            &cwd,
            local_id,
            request_id,
            option_id,
            &mut cx.chats(),
        );
        self.finish_agent_request(result.map_err(|err| err.text()), cx);
    }

    /// Accepts or rejects plan `request_id` (`cursor/create_plan`).
    pub(crate) fn respond_agent_plan(
        &mut self,
        local_id: LocalSessionId,
        request_id: &str,
        accepted: bool,
        cx: &mut ChatContext<'_>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        let result = AgentRegistry::respond_plan(
            &cwd,
            local_id,
            request_id,
            accepted,
            None,
            &mut cx.chats(),
        );
        self.finish_agent_request(result.map_err(|err| err.text()), cx);
    }

    /// Turns delegation to other agents on or off for one chat.
    pub(crate) fn set_agent_chat_delegation(
        &mut self,
        local_id: LocalSessionId,
        enabled: bool,
        cx: &mut ChatContext<'_>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        AgentRegistry::set_chat_delegation(&cwd, local_id, enabled, &mut cx.chats());
        self.set_info(if enabled {
            tr!("agents.event_ui.delegation_on_for_this_chat_applies")
        } else {
            tr!("agents.event_ui.delegation_off_for_this_chat")
        });
        cx.notify();
    }

    /// Stops the delegated subagent shown by block `launch_call_id`.
    pub(crate) fn stop_delegated_subagent(
        &self,
        local_id: LocalSessionId,
        launch_call_id: &str,
        cx: &mut ChatContext<'_>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        AgentRegistry::stop_subagent(
            &creso_chats::agent_registry::normalize_workspace_path(&cwd),
            local_id,
            launch_call_id,
            &mut cx.chats(),
        );
        cx.notify();
    }
}
