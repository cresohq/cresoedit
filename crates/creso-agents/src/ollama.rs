//! Local models served by [Ollama](https://ollama.com) for Codex, `OpenCode`, and Claude Code chats.
//!
//! While the setting is on, each of these providers gets a built-in "Ollama" account profile
//! (see [`crate::AgentProfilesConfig::ensure_defaults`]). A chat on that profile lists the
//! installed models from `GET /api/tags` and starts its agent with the provider settings
//! `ollama launch <agent>` uses (see the `launch` module). Nothing here runs while the setting is
//! off.

pub(crate) mod launch;
mod session;
mod tags;

use serde::{Deserialize, Serialize};

use crate::ProviderId;

pub(crate) use session::{OllamaChat, prepare_or_report};
pub use tags::{fetch_ollama_models, parse_ollama_tags};

/// Host of a local Ollama server.
pub const DEFAULT_OLLAMA_HOST: &str = "http://127.0.0.1:11434";

/// Label of the built-in Ollama profile.
pub const OLLAMA_PROFILE_LABEL: &str = "Ollama";

/// Providers that get an "Ollama" profile while the setting is on.
pub const OLLAMA_PROVIDERS: [ProviderId; 3] =
    [ProviderId::Codex, ProviderId::OpenCode, ProviderId::Claude];

/// Whether `provider` can run on Ollama.
pub const fn supports_ollama(provider: ProviderId) -> bool {
    matches!(
        provider,
        ProviderId::Codex | ProviderId::OpenCode | ProviderId::Claude
    )
}

/// Profile ID of `provider`'s built-in Ollama profile. The `:` never appears in the IDs of
/// profiles users add, so the two cannot collide.
pub fn ollama_profile_id(provider: ProviderId) -> String {
    format!("{}:ollama", provider.as_str())
}

/// The Ollama setting in Settings → Providers (stored in `agents.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OllamaSettings {
    /// Whether Codex, `OpenCode`, and Claude Code get an "Ollama" profile.
    pub enabled: bool,
    /// Base URL of the Ollama server, as the user entered it.
    pub host: String,
    /// Model last picked in an Ollama chat; new Ollama chats start on it when it is installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_model: Option<String>,
}

impl Default for OllamaSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            host: DEFAULT_OLLAMA_HOST.to_owned(),
            last_model: None,
        }
    }
}

impl OllamaSettings {
    /// Whether nothing differs from the defaults (then it is not written to `agents.json`).
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The normalized host chats connect to (see [`normalize_host`]).
    pub fn base_url(&self) -> String {
        normalize_host(&self.host)
    }
}

/// Turns what the user entered into a base URL without a trailing slash: an empty host is
/// [`DEFAULT_OLLAMA_HOST`], and a host without a scheme gets `http://`.
pub fn normalize_host(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return DEFAULT_OLLAMA_HOST.to_owned();
    }
    if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("http://{trimmed}")
    }
}

/// The Ollama server a built-in Ollama profile runs on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OllamaBackend {
    /// Normalized base URL (see [`normalize_host`]).
    pub host: String,
    /// Model new chats prefer (the last one picked), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[cfg(test)]
mod tests;
