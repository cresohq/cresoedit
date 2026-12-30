//! Stopping a running turn and answering its permission prompts, including prompts a delegated
//! subagent raised in the chat.

use crate::words::ChatError;
use std::path::Path;

use crate::context::Cx;
use creso_agents::delegation as runs;
use creso_agents::{AgentRunState, LocalSessionId};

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
        cx: &mut Cx<'_>,
    ) -> Result<(), creso_agents::AgentError> {
        if !cx.has_global::<Self>() {
            return Ok(());
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        if Self::cancel_usage_limit_continue_if_idle(&canonical_cwd, local_id, cx) {
            return Ok(());
        }
        Self::close_setup(&canonical_cwd, local_id, cx);
        Self::interrupt_turn(&canonical_cwd, local_id, cx)
    }

    /// Ends the running turn, for the user or for a message that goes first. Setup changes that
    /// wait for the user stay open.
    pub(in crate::agent_registry) fn interrupt_turn(
        cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut Cx<'_>,
    ) -> Result<(), creso_agents::AgentError> {
        let canonical_cwd = normalize_workspace_path(cwd);
        if Self::stop_before_sending(&canonical_cwd, local_id, cx) {
            return Ok(());
        }
        let res = cx.global::<Self>().hub.cancel_turn(local_id);
        if res.is_ok() {
            Self::with_session_mut(&canonical_cwd, local_id, cx, |session| {
                session.turn_stopped = session.run_state.is_busy();
            });
        }
        runs::cancel_runs_of(&mut RunHost(cx), &canonical_cwd, local_id);
        res
    }

    /// Answers a pending permission prompt on `local_id`.
    ///
    /// # Errors
    /// [`ChatError::AlreadyAnswered`] when the chat does not wait for this request any more;
    /// otherwise an error if the agent hub cannot deliver the response.
    pub fn respond_permission(
        cwd: &Path,
        local_id: LocalSessionId,
        request_id: String,
        option_id: String,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        if !cx.has_global::<Self>() {
            return Err(ChatError::RegistryUnavailable);
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        if runs::routed_child(&request_id).is_some()
            && !cx
                .global::<Self>()
                .workspaces
                .get(&canonical_cwd)
                .and_then(|rt| rt.session(local_id))
                .is_some_and(|chat| chat.awaits_permission(&request_id))
        {
            return Err(ChatError::AlreadyAnswered);
        }
        if let Some(res) = runs::answer_routed_permission(
            &mut RunHost(cx),
            &canonical_cwd,
            local_id,
            &request_id,
            option_id.clone(),
        ) {
            return res.map_err(ChatError::from);
        }
        let res = cx.update_global::<Self, _>(|reg, _| {
            let open = match reg.answer_archive_permission(local_id, &request_id) {
                Some(open) => open,
                None => reg
                    .workspaces
                    .get_mut(&canonical_cwd)
                    .and_then(|rt| rt.session_mut(local_id))
                    .is_some_and(|session| {
                        let open = session.settle_permission(&request_id);
                        if open && session.pending_permission.is_none() {
                            session.run_state = AgentRunState::Working;
                        }
                        open
                    }),
            };
            if !open {
                return Err(ChatError::AlreadyAnswered);
            }
            reg.hub
                .respond_permission(local_id, request_id, option_id)
                .map_err(ChatError::from)
        });
        runs::surface_prompt_of(&mut RunHost(cx), &canonical_cwd, local_id);
        res
    }
}
