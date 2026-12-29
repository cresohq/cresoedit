//! The approval mode reaching live chats: Claude Code switches its own permission mode to match
//! (see [`creso_agents::claude_mode`]), and the Remote Companion's single permission control.

use std::path::Path;

use creso_agents::claude_mode::{
    MODE_OPTION_ID, PLAN_MODE, PermissionChoice, claude_mode_for, claude_mode_option,
    is_plan_active,
};
use creso_agents::{ApprovalMode, LocalSessionId, ProviderId};
use creso_kit::{App, BorrowAppContext};
use tracing::debug;

use crate::agent_panel::AgentSessionState;
use crate::agent_registry::AgentRegistry;
use crate::agent_registry::runtime::normalize_workspace_path;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

/// The Claude mode that ends plan mode in `session` under `approval`; `None` when the chat is not
/// a Claude chat in plan mode.
pub(in crate::agent_registry) fn plan_exit_mode(
    session: &AgentSessionState,
    approval: ApprovalMode,
) -> Option<&'static str> {
    if session.provider != ProviderId::Claude {
        return None;
    }
    let mode = claude_mode_option(&session.config_options).filter(|opt| is_plan_active(opt))?;
    Some(claude_mode_for(approval, &mode.choices))
}

impl AgentRegistry {
    /// Sends `mode` to every live Claude and Codex chat of the workspace at `cwd` (delegated subagents
    /// included). Full Auto chats keep Full Auto.
    pub fn push_approval_mode(cwd: &Path, mode: ApprovalMode, cx: &App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let reg = cx.global::<Self>();
        let Some(runtime) = reg.workspaces.get(&canonical_cwd) else {
            return;
        };
        for session in &runtime.sessions {
            if !matches!(session.provider, ProviderId::Claude | ProviderId::Codex)
                || session.full_auto
            {
                continue;
            }
            // Chats that are not connected get the mode when they connect.
            if let Err(err) = reg.hub.set_approval_mode(session.local_id, mode) {
                debug!(local_id = session.local_id, %err, "Approval mode not sent");
            }
        }
    }

    /// Switches the Claude chat `local_id` in or out of plan mode. Leaving plan mode returns to
    /// the mode the approval mode names.
    ///
    /// # Errors
    /// Returns an error if the agent hub cannot deliver the mode change.
    pub fn set_claude_plan_mode(
        cwd: &Path,
        local_id: LocalSessionId,
        plan: bool,
        cx: &mut App,
    ) -> Result<(), creso_agents::AgentError> {
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return Ok(());
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let approval = cx
            .global::<SharedAgentProfiles>()
            .config
            .approval_mode_for_workspace(&canonical_cwd);
        let session = cx
            .global::<Self>()
            .workspaces
            .get(&canonical_cwd)
            .and_then(|rt| rt.session(local_id));
        let value = match session {
            Some(s) if plan && s.provider == ProviderId::Claude && !s.full_auto => Some(PLAN_MODE),
            Some(s) if !plan => plan_exit_mode(s, approval),
            _ => None,
        };
        let Some(value) = value else {
            return Ok(());
        };
        let live_id = Self::ensure_session_connected(&canonical_cwd, local_id, cx);
        Self::set_config_option(
            &canonical_cwd,
            live_id,
            MODE_OPTION_ID.to_owned(),
            value.to_owned(),
            cx,
        )
    }

    /// A choice in the Remote Companion's permission control of the chat `chat_id`.
    pub(in crate::agent_registry) fn handle_remote_permission(
        cwd: &Path,
        chat_id: &str,
        value: &str,
        cx: &mut App,
    ) {
        let Some(choice) = PermissionChoice::parse(value) else {
            return;
        };
        let canonical_cwd = normalize_workspace_path(cwd);
        let Some(local_id) = Self::find_local_id_by_chat_id(&canonical_cwd, chat_id, cx) else {
            return;
        };
        // A Full Auto chat (Creso Pilot, routines) keeps Full Auto and changes nothing else.
        let full_auto = cx
            .global::<Self>()
            .workspaces
            .get(&canonical_cwd)
            .and_then(|rt| rt.session(local_id))
            .is_none_or(|s| s.full_auto);
        if full_auto {
            return;
        }
        let result = match choice {
            PermissionChoice::Plan => {
                Self::set_claude_plan_mode(&canonical_cwd, local_id, true, cx)
            }
            PermissionChoice::Approval(mode) => {
                Self::set_workspace_approval_mode(&canonical_cwd, mode, cx);
                Self::set_claude_plan_mode(&canonical_cwd, local_id, false, cx)
            }
        };
        if let Err(err) = result {
            debug!(%err, chat_id, "Remote permission change not applied");
        }
        Self::notify_workspace_windows(&canonical_cwd, cx);
    }

    /// Saves `mode` as the approval mode of the workspace at `cwd` and sends it to its chats.
    fn set_workspace_approval_mode(cwd: &Path, mode: ApprovalMode, cx: &mut App) {
        if !cx.has_global::<SharedAgentProfiles>() {
            return;
        }
        let mut updated = cx.global::<SharedAgentProfiles>().config.clone();
        if updated.approval_mode_for_workspace(cwd) != mode {
            updated.set_approval_mode_for_workspace(cwd, mode);
            cx.update_global::<SharedAgentProfiles, _>(|shared, _| shared.persist(updated));
        }
        Self::push_approval_mode(cwd, mode, cx);
    }
}
