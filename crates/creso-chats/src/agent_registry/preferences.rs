//! Remembering the model and thinking level picked in a chat for future new chats; the approval
//! mode reaching live chats lives in [`approval`].

use std::path::Path;

use crate::context::{Cx, ReadCx};
use creso_agents::{CustomServerBackend, ProviderId};

use super::AgentRegistry;

pub(super) mod approval;

impl AgentRegistry {
    /// The custom server of the profile `profile_id`, if it is one's.
    pub(super) fn custom_server_profile<'a>(
        profile_id: Option<&str>,
        cx: &'a ReadCx<'_>,
    ) -> Option<&'a CustomServerBackend> {
        cx.profiles()?.profile_custom_server(profile_id)
    }

    /// Persists a model (`kind.0`) or thinking level (`kind.1`) choice as the workspace's
    /// preferred value for `provider`, so future new chats there inherit it. A model picked in a
    /// chat on a model server (Ollama or a custom one) is remembered for that server only, so cloud
    /// chats keep their own model.
    pub(super) fn remember_provider_preference(
        session_cwd: &Path,
        (provider, profile_id): (ProviderId, Option<&str>),
        (is_model, is_thought): (bool, bool),
        option_id: &str,
        value: &str,
        cx: &mut Cx<'_>,
    ) {
        if !(is_model || is_thought) {
            return;
        }
        let Some(mut updated_cfg) = cx.profiles().cloned() else {
            return;
        };
        if is_model && updated_cfg.is_server_profile(profile_id) {
            updated_cfg.remember_server_model(profile_id, value);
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
        cx.save_profiles(updated_cfg);
    }
}
