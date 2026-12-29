//! Hidden one-shot sessions (AI commit message, inline edit) owned by one window.

use crate::words::ChatError;
use std::path::Path;

use crate::context::Cx;
use creso_agents::{ApprovalMode, LocalSessionId, SessionLaunchSpec, oneshot_low_effort_config};
use tracing::info;

use super::AgentRegistry;
use super::cli_cache::SharedCliState;
use crate::agent_panel::AgentSessionState;
pub use creso_chats_client::ephemeral::{EphemeralFailure, EphemeralRequest, EphemeralResult};

impl AgentRegistry {
    /// Spawns a dock-hidden agent session for an AI commit message or inline edit.
    ///
    /// # Errors
    /// Returns an error if the registry or provider is unavailable, or the CLI fails to start.
    pub fn spawn_ephemeral_session(
        cwd: &Path,
        owner_window: u64,
        request: EphemeralRequest,
        cx: &mut Cx<'_>,
    ) -> Result<LocalSessionId, ChatError> {
        let EphemeralRequest {
            provider,
            model,
            title,
            prompt,
        } = request;
        let Some(profiles) = cx.profiles().cloned().filter(|_| cx.has_global::<Self>()) else {
            return Err(ChatError::RegistryUnavailable);
        };
        if !profiles.is_provider_enabled(provider) {
            return Err(ChatError::ProviderDisabled(provider));
        }
        let Some(binary) = SharedCliState::resolve_binary(provider, &profiles, cx) else {
            return Err(ChatError::CliNotFound(provider));
        };

        let canonical_cwd = Self::startable_path(cwd, cx)?;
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

        let now = cx.now();
        let local_id = cx.update_global::<Self, Result<LocalSessionId, ChatError>>(|reg, _| {
            let local_id = reg
                .hub
                .spawn_session(spec)
                .map_err(|err| super::commands::failed_to_start(provider, &err))?;
            let runtime = reg.ensure_workspace_mut(&canonical_cwd, false);
            let chat_id = runtime.alloc_chat_id(provider);
            let mut state = AgentSessionState::new(
                local_id,
                chat_id,
                canonical_cwd.clone(),
                provider,
                profile.as_ref(),
                None,
                title,
            );
            state.turn_started_at = Some(now);
            state.ephemeral = true;
            state.owner_window_id = Some(owner_window);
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
    pub fn discard_ephemeral_session(local_id: LocalSessionId, cx: &mut Cx<'_>) {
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
