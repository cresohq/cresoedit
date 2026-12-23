//! The user's own OpenAI-compatible servers (LM Studio, llama.cpp's `llama-server`, Unsloth,
//! vLLM, …) for Codex, `OpenCode`, GitHub Copilot, and Qwen Code chats.
//!
//! Every server set up in Settings → Providers adds an account profile to each of these
//! providers (see [`crate::AgentProfilesConfig::ensure_defaults`]). A chat on such a profile
//! lists the server's models from `GET /v1/models` and starts its agent with the server's
//! address and key (see the `launch` module). The API key is kept in the
//! [`CredentialStore`](crate::CredentialStore), never in `agents.json`. Nothing here runs while
//! no server is set up.

mod chat;
mod launch;
mod models;
mod url;

use serde::{Deserialize, Serialize};

use crate::ProviderId;

pub(crate) use chat::{CustomServerChat, codex_server_error};
pub(crate) use launch::{model_from_option_value, model_option_value};
pub use models::{ServerCheck, ServerModel, check_server, parse_server_models};
pub use url::normalize_base_url;

/// Address LM Studio's server uses by default.
pub const LM_STUDIO_BASE_URL: &str = "http://127.0.0.1:1234/v1";
/// Address llama.cpp's `llama-server` uses by default.
pub const LLAMA_CPP_BASE_URL: &str = "http://127.0.0.1:8080/v1";

/// Providers that can run on a custom server.
///
/// The others offer no way to point them at one
/// without changing their own configuration files (Grok, Pi), have no custom servers (Cursor,
/// Antigravity), or need an Anthropic-compatible API (Claude Code).
pub const CUSTOM_SERVER_PROVIDERS: [ProviderId; 4] = [
    ProviderId::Codex,
    ProviderId::OpenCode,
    ProviderId::Copilot,
    ProviderId::Qwen,
];

/// Whether `provider` can run on a custom server.
pub const fn supports_custom_server(provider: ProviderId) -> bool {
    matches!(
        provider,
        ProviderId::Codex | ProviderId::OpenCode | ProviderId::Copilot | ProviderId::Qwen
    )
}

/// Whether `provider` only talks to the Responses API (`/v1/responses`). The other providers
/// use chat completions, which every OpenAI-compatible server has.
const fn needs_responses_api(provider: ProviderId) -> bool {
    matches!(provider, ProviderId::Codex)
}

/// Profile ID of `provider`'s profile for the server `server_id`. The `:` never appears in the
/// IDs of profiles users add, so the two cannot collide.
pub fn custom_server_profile_id(provider: ProviderId, server_id: &str) -> String {
    format!("{}:server-{server_id}", provider.as_str())
}

/// Whether `profile_id` is `provider`'s profile for some custom server, whether or not that
/// server still exists.
pub(crate) fn is_custom_server_profile_id(provider: ProviderId, profile_id: &str) -> bool {
    profile_id
        .strip_prefix(provider.as_str())
        .is_some_and(|rest| rest.starts_with(":server-"))
}

/// A server set up in Settings → Providers (stored in `agents.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomServer {
    /// Stable ID, made from the name the server was added with. Names the stored API key.
    pub id: String,
    /// Name the user gave the server; the label of its account profiles.
    pub name: String,
    /// Normalized base URL (see [`normalize_base_url`]).
    pub base_url: String,
    /// Whether an API key for the server is stored in the credential store.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_api_key: bool,
    /// Whether the server offers the Responses API, once a check found out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub responses_api: Option<bool>,
    /// Model last picked in a chat on this server; new chats start on it while it exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_model: Option<String>,
}

impl CustomServer {
    /// Whether chats of `provider` can run on this server. A server without the Responses API
    /// offers no Codex account; one that was never checked gets the benefit of the doubt.
    pub fn supports(&self, provider: ProviderId) -> bool {
        supports_custom_server(provider)
            && !(needs_responses_api(provider) && self.responses_api == Some(false))
    }

    /// What the account profiles of this server need to know.
    pub(crate) fn backend(&self) -> CustomServerBackend {
        CustomServerBackend {
            id: self.id.clone(),
            name: self.name.clone(),
            base_url: self.base_url.clone(),
            has_api_key: self.has_api_key,
            model: self.last_model.clone(),
        }
    }
}

/// The server a custom server's account profile runs on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomServerBackend {
    /// [`CustomServer::id`].
    pub id: String,
    /// [`CustomServer::name`].
    pub name: String,
    /// Normalized base URL (see [`normalize_base_url`]).
    pub base_url: String,
    /// Whether the server's API key is in the credential store.
    #[serde(default)]
    pub has_api_key: bool,
    /// Model new chats prefer (the last one picked), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[cfg(test)]
mod tests;
