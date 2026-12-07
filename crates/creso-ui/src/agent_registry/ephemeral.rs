//! Hidden one-shot sessions (AI commit message) owned by one window.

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
use crate::app_state::SharedAgentProfiles;

impl AgentRegistry {
    /// Spawns a dock-hidden ephemeral session (e.g. AI commit message generation) owned by
    /// `owner_window`.
    pub(crate) fn spawn_ephemeral_session(
        cwd: &Path,
        owner_window: WindowId,
        provider: ProviderId,
        prompt: String,
        cx: &mut App,
    ) -> Result<LocalSessionId, String> {
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return Err(String::from("Agent registry unavailable."));
        }
        let profiles = cx.global::<SharedAgentProfiles>().config.clone();
        if !profiles.is_provider_enabled(provider) {
            return Err(format!(
                "{} is disabled — enable it in Settings → Agents.",
                provider.display_name()
            ));
        }
        let Some(binary) = SharedCliState::resolve_binary(provider, &profiles, cx) else {
            return Err(format!(
                "{} CLI is not installed yet — install it in Settings → Agents.",
                provider.display_name()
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
            initial_model: None,
            initial_config,
            approval_mode: ApprovalMode::AutoApprove,
            codex_network_access: false,
            oneshot_text: true,
            unattended: false,
            extra_env: Vec::new(),
            restore_cwd: None,
        };

        let local_id = cx.update_global::<Self, Result<LocalSessionId, String>>(|reg, _| {
            let local_id = reg
                .hub
                .spawn_session(spec)
                .map_err(|err| format!("Failed to start {}: {err}", provider.display_name()))?;
            let runtime = reg.ensure_workspace_mut(&canonical_cwd, false);
            let chat_id = runtime.alloc_chat_id(provider);
            let mut state = AgentSessionState::new(
                local_id,
                chat_id,
                canonical_cwd.clone(),
                provider,
                profile.as_ref(),
                None,
                String::from("Commit message"),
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
    pub(crate) fn discard_ephemeral_session(local_id: LocalSessionId, cx: &mut App) {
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
