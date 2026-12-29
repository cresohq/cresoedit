//! Delegation in the app: the switch of each chat, and the app as the host of delegated runs.
//!
//! What happens in a run is decided in [`creso_agents::delegation`]. [`RunHost`] gives it the
//! open sessions and the app's settings and timers.
//!
//! Unused means free: no global exists and nothing runs until the first delegation call.

mod host;

use std::path::Path;
use std::time::Instant;

use creso_agents::creso_mcp::delegation::{
    ResolvedTarget, delegation_guidance, fit_efforts, resolve_targets, system_prompt_channel,
};
use creso_agents::delegation::{DelegationCall, ProbeKey, TargetProblems, target_problems};
use creso_agents::{LocalSessionId, ProviderId};
use creso_core::agent_delegation::AgentDelegationSettings;
use creso_kit::{App, BorrowAppContext};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use tracing::info;

pub(super) use self::host::RunHost;
use super::AgentRegistry;
use super::runtime::normalize_workspace_path;
use crate::agent_panel::AgentSessionState;
use crate::model_catalog::ModelCatalog;

impl AgentRegistry {
    /// The targets a chat could delegate to right now.
    #[must_use]
    pub fn delegation_targets(settings: &AgentDelegationSettings, cx: &App) -> Vec<ResolvedTarget> {
        let mut targets = cx
            .try_global::<SharedAgentProfiles>()
            .map_or_default(|profiles| resolve_targets(settings, &profiles.config));
        fit_efforts(&mut targets, |provider, model| {
            ModelCatalog::thought_options(provider, model, cx)
        });
        targets
    }

    /// Why targets cannot run now, as far as CresoEdit knows without probing.
    #[must_use]
    pub fn target_problems(cx: &App) -> TargetProblems {
        target_problems(host::knowledge(cx), Instant::now())
    }

    /// Starts a delegated run for `call`, or acts on an earlier one (see
    /// [`creso_agents::delegation::start`]).
    pub fn delegate(call: DelegationCall, cx: &mut App) {
        creso_agents::delegation::start(&mut RunHost(cx), call);
    }

    /// Stops the subagent that block `launch_call_id` of chat session `local_id` shows.
    pub fn stop_subagent(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        launch_call_id: &str,
        cx: &mut App,
    ) {
        creso_agents::delegation::stop_run(
            &mut RunHost(cx),
            canonical_cwd,
            local_id,
            launch_call_id,
        );
    }

    /// Remembers which delegation targets are ready, from a probe of their CLIs.
    pub fn record_target_readiness(results: Vec<(ProbeKey, Option<String>)>, cx: &mut App) {
        creso_agents::delegation::record_readiness(&mut RunHost(cx), results);
    }

    /// The guidance for the system prompt of a new connection of a chat with the delegation
    /// tools, when `provider` has that channel and a target is usable.
    pub(crate) fn launch_guidance(provider: ProviderId, cx: &App) -> Option<String> {
        if !system_prompt_channel(provider) {
            return None;
        }
        let settings = crate::host::config(cx)
            .map(|config| &config.agent_delegation)
            .filter(|settings| settings.is_active())?;
        delegation_guidance(&Self::delegation_targets(settings, cx), settings)
    }

    /// Whether the user turned delegation on for chat `chat_id` of `project`.
    #[must_use]
    pub fn chat_delegation_enabled(project: &Path, chat_id: &str, cx: &App) -> bool {
        cx.try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(&normalize_workspace_path(project)))
            .and_then(|runtime| runtime.session_by_chat_id(chat_id))
            .is_some_and(|session| session.delegation.enabled)
    }

    /// The provider of chat `chat_id` of `project`, when it is open.
    #[must_use]
    pub fn chat_provider(project: &Path, chat_id: &str, cx: &App) -> Option<ProviderId> {
        cx.try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(&normalize_workspace_path(project)))
            .and_then(|runtime| runtime.session_by_chat_id(chat_id))
            .map(|session| session.provider)
    }

    /// Turns delegation on or off for one chat. An idle connected chat is parked so its next
    /// message reconnects with (or without) the delegation tools.
    pub fn set_chat_delegation(cwd: &Path, local_id: LocalSessionId, enabled: bool, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        cx.update_global::<Self, _>(|reg, cx| {
            let Some(session) = reg
                .workspaces
                .get_mut(&canonical)
                .and_then(|rt| rt.session_mut(local_id))
                .filter(|session| !session.ephemeral && session.delegation.enabled != enabled)
            else {
                return;
            };
            session.delegation.enabled = enabled;
            if !enabled {
                session.delegation.guidance_sent = false;
            }
            reg.persist_live_session_inner(&canonical, local_id, cx);
        });
        Self::notify_workspace_windows(&canonical, cx);
    }

    /// Before chat session `local_id` gets a prompt: closes its CLI when it started with other
    /// delegation tools or for another model than the chat now wants, so connecting it again
    /// brings the right ones.
    /// Only an idle chat that loses nothing by reconnecting is closed.
    pub(in crate::agent_registry) fn close_if_restart_due(
        canonical: &Path,
        local_id: LocalSessionId,
        cx: &mut App,
    ) {
        let active = crate::host::config(cx).is_some_and(|c| c.agent_delegation.is_active());
        let chat_id = cx.update_global::<Self, _>(|reg, _| {
            let runtime = reg.workspaces.get(canonical)?;
            let chat_id = runtime
                .session(local_id)
                .filter(|session| {
                    delegation_restart_due(session, active) || session.is_model_restart_due()
                })?
                .chat_id
                .clone();
            reg.close_hub_session(local_id);
            let session = reg.workspaces.get_mut(canonical)?.session_mut(local_id)?;
            session.mark_parked();
            info!(local_id, "Restarting agent before the next prompt");
            Some(chat_id)
        });
        if let Some(chat_id) = chat_id {
            crate::host::revoke_chat(canonical, &chat_id, cx);
        }
    }
}

/// Whether connected chat `session` started with other delegation tools than it now wants
/// (`active`: delegation is on in Settings) and can reconnect without losing anything.
fn delegation_restart_due(session: &AgentSessionState, active: bool) -> bool {
    session.mcp.delegate_wanted != (active && session.delegation.enabled)
        && session.target.is_none()
        && session.can_restart_before_prompt()
}

#[cfg(test)]
mod tests;
