//! Stopping a running turn and answering its permission prompts, including prompts a delegated
//! subagent raised in the chat.

use std::path::Path;

use creso_agents::delegation as runs;
use creso_agents::{AgentRunState, LocalSessionId};
use creso_kit::{App, BorrowAppContext};

use crate::agent_registry::AgentRegistry;
use crate::agent_registry::delegation::RunHost;
use crate::agent_registry::runtime::normalize_workspace_path;

impl AgentRegistry {
    /// Cancels the active turn on `local_id`, or cancels a waiting usage-limit continue.
    ///
    /// # Errors
    /// Returns an error if the agent hub cannot deliver the cancellation.
    pub fn cancel_turn(
        cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) -> Result<(), creso_agents::AgentError> {
        if !cx.has_global::<Self>() {
            return Ok(());
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        if Self::cancel_usage_limit_continue_if_idle(&canonical_cwd, local_id, cx) {
            return Ok(());
        }
        let res = cx.global::<Self>().hub.cancel_turn(local_id);
        runs::cancel_runs_of(&mut RunHost(cx), &canonical_cwd, local_id);
        Self::notify_workspace_windows(&canonical_cwd, cx);
        res
    }

    /// Answers a pending permission prompt on `local_id`.
    ///
    /// # Errors
    /// Returns an error if the agent hub cannot deliver the response.
    pub fn respond_permission(
        cwd: &Path,
        local_id: LocalSessionId,
        request_id: String,
        option_id: String,
        cx: &mut App,
    ) -> Result<(), creso_agents::AgentError> {
        if !cx.has_global::<Self>() {
            return Ok(());
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        if let Some(res) = runs::answer_routed_permission(
            &mut RunHost(cx),
            &canonical_cwd,
            local_id,
            &request_id,
            option_id.clone(),
        ) {
            Self::notify_workspace_windows(&canonical_cwd, cx);
            return res;
        }
        let res = cx.update_global::<Self, _>(|reg, _| {
            if !reg.answer_archive_permission(local_id, &request_id)
                && let Some(rt) = reg.workspaces.get_mut(&canonical_cwd)
                && let Some(s) = rt.session_mut(local_id)
            {
                s.settle_permission(&request_id);
                if s.pending_permission.is_none() {
                    s.run_state = AgentRunState::Working;
                }
            }
            reg.hub.respond_permission(local_id, request_id, option_id)
        });
        runs::surface_prompt_of(&mut RunHost(cx), &canonical_cwd, local_id);
        Self::notify_workspace_windows(&canonical_cwd, cx);
        res
    }
}
