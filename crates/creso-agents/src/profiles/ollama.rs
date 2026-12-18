//! The Ollama setting and the built-in "Ollama" profiles it adds.

use super::AgentProfilesConfig;
use crate::ollama::launch::model_from_option_value;
use crate::ollama::{
    OLLAMA_PROFILE_LABEL, OLLAMA_PROVIDERS, OllamaBackend, ollama_profile_id, supports_ollama,
};
use crate::{AccountProfile, ProviderId};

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
}

#[cfg(test)]
mod tests;
