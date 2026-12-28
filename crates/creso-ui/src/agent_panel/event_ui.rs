//! Window-side handlers for approval actions and ephemeral (commit message, inline edit) results.

use creso_agents::LocalSessionId;
use creso_kit::Context;

use crate::agent_registry::{
    AgentRegistry, EphemeralFailure, EphemeralResult, sanitize_ai_commit_message,
};
use crate::git_panel::AiCommitGenState;
use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    /// Receives the completed or failed result of a window-owned ephemeral turn: an inline edit,
    /// a proposal for a merge conflict, or an AI commit message.
    pub(crate) fn handle_ephemeral_result(
        &mut self,
        local_id: LocalSessionId,
        result: EphemeralResult,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(result) = crate::inline_edit::handle_result(self, local_id, result, cx) else {
            return;
        };
        let Some(result) =
            crate::workspace::merge_conflicts::handle_result(self, local_id, result, cx)
        else {
            return;
        };
        if self.git.ai_commit_gen.session_id() != Some(local_id) {
            return;
        }
        self.git.ai_commit_gen = AiCommitGenState::Idle;
        let target_repo = self.git.ai_commit_gen_repo.take();
        match result.map(|text| text.map(|text| sanitize_ai_commit_message(&text))) {
            Ok(Some(message)) if !message.is_empty() => {
                self.git.pending_ai_commit_text = Some((target_repo, message));
                self.set_info(tr!("agents.event_ui.ai_commit_message_ready"));
            }
            Ok(_) => {
                self.set_error(tr!(
                    "agents.event_ui.agent_returned_an_empty_commit_message"
                ));
            }
            Err(EphemeralFailure::Error(err)) => {
                self.set_error(tr!("agents.event_ui.commit_message_agent_failed", err));
            }
            Err(EphemeralFailure::Exited) => {
                self.set_error(tr!("agents.event_ui.commit_message_agent_exited_before"));
            }
        }
        cx.notify();
    }

    /// Shows why a request to the running agent failed and redraws the panel.
    pub(super) fn finish_agent_request<E: std::fmt::Display>(
        &mut self,
        result: Result<(), E>,
        cx: &mut Context<'_, Self>,
    ) {
        if let Err(err) = result {
            self.report_error(crate::user_error::ErrorDomain::Agent, &err);
        }
        cx.notify();
    }

    /// Sends the user's approval decision back to the paused agent subprocess.
    pub(crate) fn respond_agent_permission(
        &mut self,
        local_id: LocalSessionId,
        request_id: String,
        option_id: String,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        let result = AgentRegistry::respond_permission(&cwd, local_id, request_id, option_id, cx);
        self.finish_agent_request(result, cx);
    }

    /// Accepts or rejects a pending Cursor plan (`cursor/create_plan`).
    pub(crate) fn respond_agent_plan(
        &mut self,
        local_id: LocalSessionId,
        accepted: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        let result = AgentRegistry::respond_plan(&cwd, local_id, accepted, None, cx);
        self.finish_agent_request(result, cx);
    }

    /// Turns delegation to other agents on or off for one chat.
    pub(crate) fn set_agent_chat_delegation(
        &mut self,
        local_id: LocalSessionId,
        enabled: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        AgentRegistry::set_chat_delegation(&cwd, local_id, enabled, cx);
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
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        creso_agents::delegation::stop_run(
            &mut crate::agent_registry::delegation::RunHost(cx),
            &crate::agent_registry::normalize_workspace_path(&cwd),
            local_id,
            launch_call_id,
        );
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use crate::agent_registry::sanitize_ai_commit_message;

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
