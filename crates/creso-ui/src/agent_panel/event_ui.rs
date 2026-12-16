//! Window-side handlers for approval actions and ephemeral (commit message, inline edit) results.

use creso_agents::LocalSessionId;
use gpui_kit::Context;

use crate::agent_registry::{
    AgentRegistry, EphemeralFailure, EphemeralResult, sanitize_ai_commit_message,
};
use crate::git_panel::AiCommitGenState;
use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    /// Receives the completed or failed result of a window-owned ephemeral turn: an inline edit
    /// or an AI commit message.
    pub(crate) fn handle_ephemeral_result(
        &mut self,
        local_id: LocalSessionId,
        result: EphemeralResult,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(result) = crate::inline_edit::handle_result(self, local_id, result, cx) else {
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
                self.set_info("AI commit message ready");
            }
            Ok(_) => {
                self.set_error("Agent returned an empty commit message.");
            }
            Err(EphemeralFailure::Error(err)) => {
                self.set_error(format!("Commit message agent failed: {err}"));
            }
            Err(EphemeralFailure::Exited) => {
                self.set_error("Commit message agent exited before finishing.");
            }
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
        if let Err(err) =
            AgentRegistry::respond_permission(&cwd, local_id, request_id, option_id, cx)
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
        let cwd = self.bound_agent_cwd(cx);
        if let Err(err) = AgentRegistry::respond_plan(&cwd, local_id, accepted, None, cx) {
            self.report_error(crate::user_error::ErrorDomain::Agent, &err);
        }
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
