//! The environment an agent process starts with, and the "Use API key" profile choice.

use std::path::Path;

use creso_ssh::RemotePath;

use super::AgentProfilesConfig;
use crate::credentials::{API_KEY_ACCOUNT_LABEL, CredentialStore};
use crate::{AccountProfile, AgentError};

impl AgentProfilesConfig {
    /// The variables an agent process for `profile` in `cwd` starts with: the profile's config
    /// folder, then `extra_env` (the chat's run environment), then the stored API key for
    /// profiles that use one, so the key wins over both and over CresoEdit's own environment.
    ///
    /// Agents on an SSH host keep the host's own sign-in and never receive the key. Reads the
    /// key from `store`: call off the UI thread.
    ///
    /// # Errors
    /// Returns [`AgentError::MissingApiKey`] when the profile uses an API key and none is stored,
    /// or the store's error when the key cannot be read.
    pub fn launch_env(
        profile: Option<&AccountProfile>,
        cwd: &Path,
        extra_env: &[(String, String)],
        store: Option<&CredentialStore>,
    ) -> Result<Vec<(String, String)>, AgentError> {
        let mut env = Self::env_overrides_for_profile(profile);
        env.extend_from_slice(extra_env);
        let Some(profile) = profile.filter(|_| Self::sends_api_key(profile, cwd)) else {
            return Ok(env);
        };
        let Some(var) = profile.provider.api_key_env_var() else {
            return Ok(env);
        };
        let key = store
            .map(|store| store.read(profile.provider))
            .transpose()?
            .flatten()
            .ok_or(AgentError::MissingApiKey(profile.provider))?;
        env.retain(|(name, _)| name != var);
        env.push((var.to_owned(), key.expose().to_owned()));
        Ok(env)
    }

    /// Whether an agent for `profile` in `cwd` runs on the stored API key: the profile uses one
    /// and the agent runs on this machine, not on an SSH host.
    pub fn sends_api_key(profile: Option<&AccountProfile>, cwd: &Path) -> bool {
        profile.is_some_and(AccountProfile::uses_api_key) && RemotePath::parse(cwd).is_none()
    }

    /// Turns the stored API key on or off for the profile `profile_id`. Its account hint shows
    /// [`API_KEY_ACCOUNT_LABEL`] while on and is cleared when turned off, so the next sign-in
    /// check fills in the account again. Returns whether anything changed.
    ///
    /// # Errors
    /// Returns [`AgentError::InvalidProfile`] for an unknown profile and
    /// [`AgentError::Unsupported`] for providers without API keys.
    pub fn set_profile_uses_api_key(
        &mut self,
        profile_id: &str,
        enabled: bool,
    ) -> Result<bool, AgentError> {
        let Some(profile) = self.profiles.iter_mut().find(|p| p.id == profile_id) else {
            return Err(AgentError::InvalidProfile(format!(
                "profile '{profile_id}' does not exist"
            )));
        };
        if profile.provider.api_key_env_var().is_none() || profile.is_model_server() {
            return Err(AgentError::Unsupported(format!(
                "{} does not use an API key from CresoEdit",
                profile.provider.display_name()
            )));
        }
        if profile.use_api_key == enabled {
            return Ok(false);
        }
        profile.use_api_key = enabled;
        profile.account_hint = enabled.then(|| API_KEY_ACCOUNT_LABEL.to_owned());
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
