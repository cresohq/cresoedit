//! Remembering the model and thinking level picked in a chat for future new chats; the approval
//! mode reaching live chats lives in [`approval`].

use std::path::Path;

use creso_agents::ProviderId;
use gpui_kit::{App, BorrowAppContext};

use super::AgentRegistry;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

pub(super) mod approval;

impl AgentRegistry {
    /// Persists a model (`kind.0`) or thinking level (`kind.1`) choice as the workspace's
    /// preferred value for `provider`, so future new chats there inherit it. A model picked in a
    /// chat on the Ollama profile `profile_id` is remembered for Ollama chats only, so cloud
    /// chats keep their own model.
    pub(super) fn remember_provider_preference(
        session_cwd: &Path,
        (provider, profile_id): (ProviderId, Option<&str>),
        (is_model, is_thought): (bool, bool),
        option_id: &str,
        value: &str,
        cx: &mut App,
    ) {
        if !(is_model || is_thought) || !cx.has_global::<SharedAgentProfiles>() {
            return;
        }
        let mut updated_cfg = cx.global::<SharedAgentProfiles>().config.clone();
        if is_model && updated_cfg.is_ollama_profile(profile_id) {
            updated_cfg.remember_ollama_model(provider, value);
        } else if is_model {
            updated_cfg.set_preferred_model_for_workspace(session_cwd, provider, value.to_owned());
        } else {
            updated_cfg.set_preferred_config_for_workspace(
                session_cwd,
                provider,
                option_id.to_owned(),
                value.to_owned(),
            );
        }
        cx.update_global::<SharedAgentProfiles, _>(|shared, _| {
            shared.persist(updated_cfg);
        });
    }
}
