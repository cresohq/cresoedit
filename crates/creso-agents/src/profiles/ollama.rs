//! The Ollama setting and the built-in "Ollama" profiles it adds.

use std::collections::BTreeMap;
use std::path::Path;

use super::AgentProfilesConfig;
use crate::ollama::launch::model_from_option_value;
use crate::ollama::{
    OLLAMA_PROFILE_LABEL, OLLAMA_PROVIDERS, OllamaBackend, ollama_profile_id, supports_ollama,
};
use crate::{AccountProfile, ChatMessageRole, ProviderId, StoredChat};

/// Model and thinking config a chat starts its next session with.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChatStartOptions {
    /// Model ID (`None`: the profile's own choice).
    pub model: Option<String>,
    /// Non-model config values (reasoning effort, thinking level).
    pub config: BTreeMap<String, String>,
}

impl AgentProfilesConfig {
    /// Makes the built-in Ollama profiles match the setting: one per Ollama provider while it is
    /// on (after the provider's other profiles), none while it is off.
    pub(super) fn sync_ollama_profiles(&mut self) {
        self.profiles.retain(|profile| !profile.is_ollama());
        if !self.ollama.enabled {
            return;
        }
        let backend = OllamaBackend {
            host: self.ollama.base_url(),
            model: self.ollama.last_model.clone(),
        };
        for provider in OLLAMA_PROVIDERS {
            self.profiles.push(AccountProfile {
                id: ollama_profile_id(provider),
                provider,
                label: OLLAMA_PROFILE_LABEL.to_owned(),
                account_hint: None,
                config_dir: None,
                is_default: false,
                use_api_key: false,
                ollama: Some(backend.clone()),
            });
        }
    }

    /// Turns the Ollama profiles on or off. Returns whether anything changed.
    pub fn set_ollama_enabled(&mut self, enabled: bool) -> bool {
        if self.ollama.enabled == enabled {
            return false;
        }
        self.ollama.enabled = enabled;
        self.ensure_defaults();
        true
    }

    /// Sets the Ollama host as entered (normalized when used). Returns whether it changed.
    pub fn set_ollama_host(&mut self, host: &str) -> bool {
        let host = host.trim();
        if self.ollama.host == host {
            return false;
        }
        host.clone_into(&mut self.ollama.host);
        self.ensure_defaults();
        true
    }

    /// Remembers the model picked in an Ollama chat of `provider` (`value` as the chat's model
    /// option sends it) as the model new Ollama chats start on.
    pub fn remember_ollama_model(&mut self, provider: ProviderId, value: &str) {
        let model = model_from_option_value(provider, value.trim());
        let model = model.as_str();
        if model.is_empty() || self.ollama.last_model.as_deref() == Some(model) {
            return;
        }
        self.ollama.last_model = Some(model.to_owned());
        self.ensure_defaults();
    }

    /// Whether chats of `provider` offer a choice of account profiles: providers with isolated
    /// accounts, and Ollama providers while the Ollama setting is on.
    pub const fn has_profile_choice(&self, provider: ProviderId) -> bool {
        provider.supports_isolated_profiles() || (self.ollama.enabled && supports_ollama(provider))
    }

    /// Whether the profile `profile_id` is a built-in Ollama profile.
    pub fn is_ollama_profile(&self, profile_id: Option<&str>) -> bool {
        profile_id
            .and_then(|id| self.profile_by_id(id))
            .is_some_and(AccountProfile::is_ollama)
    }

    /// Whether `profile_id` names the built-in Ollama profile of `provider` while that profile
    /// does not exist (the Ollama setting is off).
    pub fn has_vanished_ollama_profile(
        &self,
        provider: ProviderId,
        profile_id: Option<&str>,
    ) -> bool {
        is_ollama_profile_id(provider, profile_id)
            && profile_id.is_some_and(|id| self.profile_by_id(id).is_none())
    }

    /// What a chat of `provider` in `cwd` starts with after switching from the profile
    /// `from_profile` to `to`, given the chat's current `model` and `config`.
    ///
    /// Between an Ollama profile and any other profile (either direction) the models and
    /// options differ, so the chat's values do not carry over: it starts on the workspace's
    /// preferred config, and on the preferred model when it leaves Ollama (an Ollama chat picks
    /// its model from the installed ones). Between two other profiles it keeps its values.
    pub fn account_switch_start(
        &self,
        cwd: &Path,
        provider: ProviderId,
        from_profile: Option<&str>,
        to: &AccountProfile,
        current: ChatStartOptions,
    ) -> ChatStartOptions {
        if is_ollama_profile_id(provider, from_profile) == to.is_ollama() {
            return current;
        }
        let model = if to.is_ollama() {
            None
        } else {
            self.preferred_model_for_workspace(cwd, provider)
                .map(ToOwned::to_owned)
        };
        ChatStartOptions {
            model,
            config: self.preferred_config_for_workspace(cwd, provider),
        }
    }

    /// Moves a stored chat whose Ollama profile is gone (the setting was turned off) to the
    /// provider's active profile and the workspace's preferred model. Its Ollama session cannot
    /// be resumed there, so the next message starts a fresh one with the conversation so far.
    /// Returns whether the chat changed.
    pub fn leave_vanished_ollama_profile(&self, chat: &mut StoredChat) -> bool {
        if !self.has_vanished_ollama_profile(chat.provider, chat.profile_id.as_deref()) {
            return false;
        }
        let profile = self.active_profile(chat.provider);
        chat.profile_id = profile.map(|p| p.id.clone());
        chat.profile_label = profile.map_or_else(|| String::from("Default"), |p| p.label.clone());
        chat.account_label = profile.and_then(|p| p.account_hint.clone());
        chat.model_id = self
            .preferred_model_for_workspace(&chat.cwd, chat.provider)
            .map(ToOwned::to_owned);
        if let Some(previous) = chat.remote_session_id.take() {
            chat.previous_remote_session_id = Some(previous);
        }
        chat.needs_history_handoff = chat.messages.iter().any(|message| {
            matches!(
                message.role,
                ChatMessageRole::User | ChatMessageRole::Assistant
            ) && !message.text.trim().is_empty()
        });
        true
    }
}

/// Whether `profile_id` is the ID of `provider`'s built-in Ollama profile, whether or not that
/// profile exists right now.
pub(crate) fn is_ollama_profile_id(provider: ProviderId, profile_id: Option<&str>) -> bool {
    profile_id.is_some_and(|id| id == ollama_profile_id(provider))
}

#[cfg(test)]
mod switch_tests;
#[cfg(test)]
mod tests;
