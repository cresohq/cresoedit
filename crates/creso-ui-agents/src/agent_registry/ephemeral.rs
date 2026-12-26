//! Hidden one-shot sessions (AI commit message, inline edit) owned by one window.

use std::path::Path;

use creso_agents::{
    ApprovalMode, LocalSessionId, ProviderId, SessionLaunchSpec, oneshot_low_effort_config,
};
use gpui_kit::{App, BorrowAppContext, WindowId};
use tracing::info;

use super::AgentRegistry;
use super::cli_cache::SharedCliState;
use super::runtime::normalize_workspace_path;
use crate::agent_panel::AgentSessionState;
use crate::agent_panel::events::EPHEMERAL_TOOL_REFUSED;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

/// What one hidden oneshot session asks for.
pub struct EphemeralRequest {
    pub provider: ProviderId,
    /// Model to use; `None` picks the provider's small fast model.
    pub model: Option<String>,
    /// Session title, for logs and debugging only (the session is never shown).
    pub title: &'static str,
    pub prompt: String,
}

impl std::fmt::Debug for EphemeralRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EphemeralRequest")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

/// Why a hidden oneshot session ended without an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EphemeralFailure {
    /// The agent reported an error (not signed in, usage limit, failed start, …).
    Error(String),
    /// The CLI exited before the turn finished.
    Exited,
}

impl EphemeralFailure {
    /// The reason for a delegating agent: in English, whatever the interface language.
    pub(super) fn agent_text(&self) -> &str {
        match self {
            Self::Error(message) if EPHEMERAL_TOOL_REFUSED.matches(message) => {
                EPHEMERAL_TOOL_REFUSED.english()
            }
            Self::Error(message) => message,
            Self::Exited => "The subagent's CLI exited.",
        }
    }
}

/// The result of a hidden oneshot session: the agent's last reply (raw), or why it failed.
pub type EphemeralResult = Result<Option<String>, EphemeralFailure>;

impl AgentRegistry {
    /// Spawns a dock-hidden agent session for an AI commit message or inline edit.
    ///
    /// # Errors
    /// Returns an error if the registry or provider is unavailable, or the CLI fails to start.
    pub fn spawn_ephemeral_session(
        cwd: &Path,
        owner_window: WindowId,
        request: EphemeralRequest,
        cx: &mut App,
    ) -> Result<LocalSessionId, String> {
        let EphemeralRequest {
            provider,
            model,
            title,
            prompt,
        } = request;
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return Err(String::from(tr!(
                "agents.shared.agent_registry_unavailable"
            )));
        }
        let profiles = cx.global::<SharedAgentProfiles>().config.clone();
        if !profiles.is_provider_enabled(provider) {
            return Err(tr!(
                "agents.shared.is_disabled_enable_it_in_settings",
                provider = provider.display_name()
            ));
        }
        let Some(binary) = SharedCliState::resolve_binary(provider, &profiles, cx) else {
            return Err(tr!(
                "agents.shared.cli_is_not_installed_yet_install",
                provider = provider.display_name()
            ));
        };

        let canonical_cwd = normalize_workspace_path(cwd);
        let profile = profiles.active_profile(provider).cloned();
        let initial_config = oneshot_low_effort_config(std::collections::BTreeMap::new());
        let spec = SessionLaunchSpec {
            provider,
            binary,
            profile: profile.clone(),
            cwd: canonical_cwd.clone(),
            resume_remote_id: None,
            initial_model: model,
            initial_config,
            approval_mode: ApprovalMode::AutoApprove,
            codex_network_access: false,
            oneshot_text: true,
            access: creso_agents::SessionAccess::Interactive,
            extra_env: Vec::new(),
            restore_cwd: None,
            mcp_servers: Vec::new(),
            system_instructions: None,
        };

        let local_id = cx.update_global::<Self, Result<LocalSessionId, String>>(|reg, _| {
            let local_id = reg.hub.spawn_session(spec).map_err(|err| {
                tr!(
                    "agents.shared.failed_to_start",
                    provider = provider.display_name(),
                    err
                )
            })?;
            let runtime = reg.ensure_workspace_mut(&canonical_cwd, false);
            let chat_id = runtime.alloc_chat_id(provider);
            let mut state = AgentSessionState::new(
                local_id,
                chat_id,
                canonical_cwd.clone(),
                provider,
                profile.as_ref(),
                None,
                String::from(title),
            );
            state.ephemeral = true;
            state.owner_window_id = Some(owner_window.as_u64());
            state.prompt_queue.enqueue(prompt, Vec::new());
            runtime.sessions.push(state);
            reg.session_index.insert(local_id, canonical_cwd.clone());
            Ok(local_id)
        })?;
        info!(local_id, provider = %provider, "Spawned ephemeral agent session");
        Self::notify_workspace_windows(&canonical_cwd, cx);
        Self::ensure_working_timer_running(cx);
        Ok(local_id)
    }

    /// Closes and removes a hidden ephemeral session without persisting it to the chat store.
    pub fn discard_ephemeral_session(local_id: LocalSessionId, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let cwd = cx.update_global::<Self, _>(|reg, _| {
            reg.close_hub_session(local_id);
            let cwd = reg.session_index.remove(&local_id);
            if let Some(ref path) = cwd
                && let Some(rt) = reg.workspaces.get_mut(path)
            {
                rt.sessions.retain(|s| s.local_id != local_id);
            }
            cwd
        });
        if let Some(cwd) = cwd {
            Self::evict_if_unused(&cwd, cx);
            Self::notify_workspace_windows(&cwd, cx);
        }
    }
}
