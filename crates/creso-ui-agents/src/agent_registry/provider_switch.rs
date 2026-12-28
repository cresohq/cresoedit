use std::path::Path;

use creso_agents::{LocalSessionId, ProviderId};
use creso_kit::{App, BorrowAppContext};

use super::{AgentRegistry, SharedCliState};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

impl AgentRegistry {
    /// Moves a chat to a fresh, dormant session. Its history is sent with the next prompt.
    ///
    /// # Errors
    /// Returns an error if the registry, provider, or chat is unavailable, or the current turn is active.
    pub fn switch_session_provider(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        provider: ProviderId,
        cx: &mut App,
    ) -> Result<(), String> {
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return Err(String::from(tr!(
                "agents.shared.agent_registry_unavailable"
            )));
        }
        let profiles = &cx.global::<SharedAgentProfiles>().config;
        if !profiles.is_provider_enabled(provider)
            || !cx
                .try_global::<SharedCliState>()
                .is_some_and(|cli| cli.is_installed(provider))
        {
            return Err(tr!(
                "agents.provider_switch.is_unavailable",
                provider = provider.display_name()
            ));
        }

        cx.update_global::<Self, Result<_, String>>(|registry, cx| {
            let session = registry
                .workspaces
                .get_mut(canonical_cwd)
                .and_then(|runtime| runtime.session_mut(local_id))
                .ok_or_else(|| {
                    String::from(tr!("agents.provider_switch.chat_is_no_longer_open"))
                })?;
            if provider == session.provider {
                return Ok(());
            }
            if !session.can_switch_provider() {
                return Err(String::from(tr!(
                    "agents.shared.finish_the_current_turn_before"
                )));
            }

            let profiles = &cx.global::<SharedAgentProfiles>().config;
            let profile = profiles.active_profile(provider);
            let model = profiles
                .preferred_model_for_workspace(&session.cwd, provider)
                .map(ToOwned::to_owned);
            let chat_id = session.chat_id.clone();
            let new_id = registry.dormant_seq;
            registry.dormant_seq = new_id.saturating_add(1);
            session.adopt_switched_provider(new_id, provider, profile, model);
            registry.close_hub_session(local_id);
            registry.session_index.remove(&local_id);
            registry
                .session_index
                .insert(new_id, canonical_cwd.to_path_buf());
            registry.persist_live_session_inner(canonical_cwd, new_id, cx);
            crate::host::revoke_chat(canonical_cwd, &chat_id, cx);
            Ok(())
        })?;

        Self::reschedule_usage_limit_timer(cx);
        Self::notify_workspace_windows(canonical_cwd, cx);
        Ok(())
    }
}
