//! The approval mode reaching live chats: Claude Code switches its own permission mode to match
//! (see [`creso_agents::claude_mode`]), and the Remote Companion's single permission control.

use std::path::Path;

use crate::context::{Cx, ReadCx};
use creso_agents::claude_mode::{
    MODE_OPTION_ID, PLAN_MODE, PermissionChoice, claude_mode_for, claude_mode_option,
    is_plan_active,
};
use creso_agents::{ApprovalMode, LocalSessionId, ProviderId};
use tracing::debug;

use crate::agent_panel::AgentSessionState;
use crate::agent_registry::AgentRegistry;
use crate::agent_registry::runtime::normalize_workspace_path;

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
    /// included). Full Auto chats keep Full Auto, and chats with their own mode keep that.
    pub fn push_approval_mode(cwd: &Path, mode: ApprovalMode, cx: &ReadCx<'_>) {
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
                || session.approval.is_some()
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
        cx: &mut Cx<'_>,
    ) -> Result<(), creso_agents::AgentError> {
        let Some(profiles) = cx.profiles().filter(|_| cx.has_global::<Self>()) else {
            return Ok(());
        };
        let canonical_cwd = normalize_workspace_path(cwd);
        let session = cx
            .global::<Self>()
            .workspaces
            .get(&canonical_cwd)
            .and_then(|rt| rt.session(local_id));
        let value = match session {
            Some(s) if plan && s.provider == ProviderId::Claude && !s.full_auto => Some(PLAN_MODE),
            Some(s) if !plan => plan_exit_mode(s, s.approval_mode(&canonical_cwd, profiles)),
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

    fn has_own_approval(cwd: &Path, local_id: LocalSessionId, cx: &ReadCx<'_>) -> bool {
        let runtime = cx.global::<Self>().workspaces.get(cwd);
        runtime.is_some_and(|rt| rt.session(local_id).is_some_and(|s| s.approval.is_some()))
    }

    /// Gives the chat an approval mode of its own, which its subagents share, and saves it. The
    /// mode of the project stays.
    ///
    /// # Errors
    /// Returns an error if the agent cannot be told.
    pub fn set_own_approval(
        cwd: &Path,
        local_id: LocalSessionId,
        mode: ApprovalMode,
        cx: &mut Cx<'_>,
    ) -> Result<(), creso_agents::AgentError> {
        let cwd = normalize_workspace_path(cwd);
        let set = cx.update_global::<Self, _>(|reg, cx| {
            let Some(runtime) = reg.workspaces.get_mut(&cwd) else {
                return Ok(());
            };
            let Some(chat) = runtime.session_mut(local_id).filter(|s| !s.full_auto) else {
                return Ok(());
            };
            chat.approval = Some(mode);
            let chat_id = chat.chat_id.clone();
            let mut set = Ok(());
            for session in &mut runtime.sessions {
                let child = session.delegation.child.as_ref();
                let is_child =
                    child.is_some_and(|link| !link.read_only && link.parent_chat_id == chat_id);
                if is_child {
                    session.approval = Some(mode);
                }
                if (is_child || session.local_id == local_id) && session.hub_connected {
                    let told = reg.hub.set_approval_mode(session.local_id, mode);
                    set = set.and(told);
                }
            }
            reg.persist_live_session_inner(&cwd, local_id, cx);
            set
        });
        set.and_then(|()| Self::set_claude_plan_mode(&cwd, local_id, false, cx))
    }

    /// Answers what the chat asks and `mode` allows without asking.
    pub(crate) fn allow_what_waits(
        cwd: &Path,
        local_id: LocalSessionId,
        mode: ApprovalMode,
        cx: &mut Cx<'_>,
    ) {
        let cwd = normalize_workspace_path(cwd);
        let next = |cx: &ReadCx<'_>| {
            let chat = cx.global::<Self>().workspaces.get(&cwd)?;
            let chat = chat.session(local_id)?;
            let request = chat.pending_permission.as_ref()?;
            let allowed = request.can_auto_approve(mode, Some(&chat.cwd));
            let option = request.auto_approve_option().filter(|_| allowed)?;
            Some((request.request_id.clone(), option))
        };
        while let Some((request, option)) = next(cx) {
            let answered = Self::respond_permission(&cwd, local_id, request, option, cx);
            if let Err(error) = answered {
                debug!(%error, "A waiting question was not answered by the new mode");
                break;
            }
        }
    }

    /// A choice in the Remote Companion's permission control of the chat `chat_id`.
    pub(in crate::agent_registry) fn handle_remote_permission(
        cwd: &Path,
        chat_id: &str,
        value: &str,
        cx: &mut Cx<'_>,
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
                if !Self::has_own_approval(&canonical_cwd, local_id, cx) {
                    Self::set_workspace_approval_mode(&canonical_cwd, mode, cx);
                } else if let Err(err) = Self::set_own_approval(&canonical_cwd, local_id, mode, cx)
                {
                    debug!(%err, chat_id, "Remote permission change not applied");
                    return;
                }
                Self::set_claude_plan_mode(&canonical_cwd, local_id, false, cx)
            }
        };
        if let Err(err) = result {
            debug!(%err, chat_id, "Remote permission change not applied");
        }
    }

    /// Saves `mode` as the approval mode of the workspace at `cwd` and sends it to its chats.
    pub(crate) fn set_workspace_approval_mode(cwd: &Path, mode: ApprovalMode, cx: &mut Cx<'_>) {
        let Some(mut updated) = cx.profiles().cloned() else {
            return;
        };
        if updated.approval_mode_for_workspace(cwd) != mode {
            updated.set_approval_mode_for_workspace(cwd, mode);
            cx.save_profiles(updated);
        }
        Self::push_approval_mode(cwd, mode, cx);
    }
}
