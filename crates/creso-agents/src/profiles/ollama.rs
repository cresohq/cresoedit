//! The Ollama setting and the built-in "Ollama" profiles it adds.

use super::AgentProfilesConfig;
use crate::AccountProfile;
use crate::ollama::{OLLAMA_PROFILE_LABEL, OLLAMA_PROVIDERS, OllamaBackend, ollama_profile_id};

impl AgentProfilesConfig {
    /// Makes the built-in Ollama profiles match the setting: one per Ollama provider while it is
    /// on (after the provider's other profiles), none while it is off.
    pub(super) fn sync_ollama_profiles(&mut self) {
        self.profiles.retain(|profile| profile.ollama.is_none());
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
                custom_server: None,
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
}

#[cfg(test)]
mod tests;
