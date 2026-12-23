//! API keys stored in CresoEdit's private credential folder.
//!
//! They never go into `agents.json` or other config files. The folder holds those of providers (`agent-credentials/<provider>/api-key`) and those of custom
//! servers (`agent-credentials/server-<id>/api-key`).

use std::fmt;
use std::path::{Path, PathBuf};

use creso_core::private_file;

use crate::{AgentError, ProviderId};

/// Label shown in place of a plan or account for chats that run on a stored API key.
pub const API_KEY_ACCOUNT_LABEL: &str = "API key";

const API_KEY_FILE: &str = "api-key";

/// Longest key accepted; real keys are about a hundred bytes.
const MAX_API_KEY_BYTES: usize = 1024;

/// An API key. `Debug` never shows the value, so logging a value that holds one cannot leak it.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    /// Wraps `value` without surrounding whitespace.
    ///
    /// # Errors
    /// Returns [`AgentError::InvalidApiKey`] for an empty, overlong, or multi-line value.
    pub fn new(value: &str) -> Result<Self, AgentError> {
        let trimmed = value.trim();
        if trimmed.is_empty()
            || trimmed.len() > MAX_API_KEY_BYTES
            || trimmed.chars().any(char::is_control)
        {
            return Err(AgentError::InvalidApiKey);
        }
        Ok(Self(trimmed.to_owned()))
    }

    /// The key itself, for the agent's process environment only.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ApiKey(…)")
    }
}

/// Reads and writes stored API keys. Every method touches the disk: call off the UI thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialStore {
    root: PathBuf,
}

impl CredentialStore {
    /// The credential folder in CresoEdit's configuration directory, or `None` when the platform
    /// has none.
    pub fn for_user() -> Option<Self> {
        creso_core::paths::config_base().map(|config| Self::new(&config.join("cresoedit")))
    }

    /// The credential folder inside `config`.
    pub fn new(config: &Path) -> Self {
        Self {
            root: config.join("agent-credentials"),
        }
    }

    fn folder(&self, provider: ProviderId) -> Result<PathBuf, AgentError> {
        if provider.api_key_env_var().is_some() {
            Ok(self.root.join(provider.as_str()))
        } else {
            Err(AgentError::Unsupported(format!(
                "{} does not use an API key from CresoEdit",
                provider.display_name()
            )))
        }
    }

    /// The folder of the custom server `id`. IDs come from `agents.json`, so anything that could
    /// leave the credential folder is refused.
    fn server_folder(&self, id: &str) -> Result<PathBuf, AgentError> {
        let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
        if id.is_empty() || !id.chars().all(is_plain) {
            return Err(AgentError::CustomServer(String::from(
                "The server has an invalid ID; remove it and add it again.",
            )));
        }
        Ok(self.root.join(format!("server-{id}")))
    }

    /// The stored key of the custom server `id`, or `None` when it has none.
    ///
    /// # Errors
    /// Fails for unreadable or invalid files.
    pub fn read_server(&self, id: &str) -> Result<Option<ApiKey>, AgentError> {
        private_file::read(&self.server_folder(id)?.join(API_KEY_FILE))?
            .map(|value| {
                ApiKey::new(&value).map_err(|_| {
                    AgentError::CustomServer(String::from(
                        "The server's stored API key is unreadable; set it again in Settings → Providers.",
                    ))
                })
            })
            .transpose()
    }

    /// Stores the key of the custom server `id`, replacing an earlier one atomically. The file
    /// is readable by the user only.
    ///
    /// # Errors
    /// Fails when the file cannot be written.
    pub fn store_server(&self, id: &str, key: &ApiKey) -> Result<(), AgentError> {
        let folder = self.server_folder(id)?;
        private_file::write(&folder, API_KEY_FILE, key.expose().as_bytes())?;
        Ok(())
    }

    /// Deletes the key of the custom server `id`. Succeeds when none was stored.
    ///
    /// # Errors
    /// Fails when the file cannot be deleted.
    pub fn clear_server(&self, id: &str) -> Result<(), AgentError> {
        private_file::remove(&self.server_folder(id)?.join(API_KEY_FILE))?;
        Ok(())
    }

    /// The stored key of `provider`, or `None` when the user set none.
    ///
    /// # Errors
    /// Fails for providers without API keys and for unreadable or invalid files.
    pub fn read(&self, provider: ProviderId) -> Result<Option<ApiKey>, AgentError> {
        private_file::read(&self.folder(provider)?.join(API_KEY_FILE))?
            .map(|value| {
                ApiKey::new(&value).map_err(|_| {
                    AgentError::Io(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!(
                            "the stored {} API key is unreadable; set it again in Settings → Providers",
                            provider.display_name()
                        ),
                    ))
                })
            })
            .transpose()
    }

    /// Whether a key is stored for `provider`.
    ///
    /// # Errors
    /// Fails like [`Self::read`].
    pub fn is_set(&self, provider: ProviderId) -> Result<bool, AgentError> {
        Ok(self.read(provider)?.is_some())
    }

    /// Stores `key`, replacing an earlier one atomically. The file is readable by the user only.
    ///
    /// # Errors
    /// Fails for providers without API keys and when the file cannot be written.
    pub fn store(&self, provider: ProviderId, key: &ApiKey) -> Result<(), AgentError> {
        private_file::write(
            &self.folder(provider)?,
            API_KEY_FILE,
            key.expose().as_bytes(),
        )?;
        Ok(())
    }

    /// Deletes the stored key. Succeeds when none was stored.
    ///
    /// # Errors
    /// Fails for providers without API keys and when the file cannot be deleted.
    pub fn clear(&self, provider: ProviderId) -> Result<(), AgentError> {
        private_file::remove(&self.folder(provider)?.join(API_KEY_FILE))?;
        Ok(())
    }
}

/// The error of a failed turn whose agent answered `raw`: [`AgentError::RejectedApiKey`] when the
/// agent got the stored API key (`key_sent`) and failed because the key was rejected.
pub(crate) fn turn_error(key_sent: bool, provider: ProviderId, raw: String) -> AgentError {
    if key_sent && is_rejected_key_error(&raw) {
        AgentError::RejectedApiKey(provider)
    } else {
        AgentError::Protocol(raw)
    }
}

fn is_rejected_key_error(raw: &str) -> bool {
    const REJECTIONS: [&str; 5] = [
        "authentication required",
        "invalid api key",
        "invalid x-api-key",
        "authentication_error",
        "credit balance",
    ];
    let lower = raw.to_lowercase();
    REJECTIONS.iter().any(|needle| lower.contains(needle))
}

#[cfg(test)]
mod tests;
