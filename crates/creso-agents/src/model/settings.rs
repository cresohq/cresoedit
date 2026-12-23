use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::ProviderId;
use crate::custom_server::CustomServerBackend;
use crate::ollama::OllamaBackend;

/// A named account profile for a provider (isolated config dir for Codex, Cursor, and Claude Code; single active
/// profile with browser account switch for Antigravity).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountProfile {
    /// Unique stable profile identifier.
    pub id: String,
    /// Provider this profile belongs to.
    pub provider: ProviderId,
    /// User-facing label (e.g. `"Default"`, `"Work"`, `"Personal"`).
    pub label: String,
    /// Optional signed-in identity hint (email, workspace, or plan name).
    pub account_hint: Option<String>,
    /// Optional isolated configuration directory for the provider.
    /// `None` means the CLI's standard default location (`~/.codex`, `~/.cursor`, or OS keyring).
    pub config_dir: Option<PathBuf>,
    /// Whether this is the built-in default profile that cannot be deleted.
    pub is_default: bool,
    /// Whether chats run on the API key stored in CresoEdit instead of the CLI's own sign-in.
    /// Only takes effect for providers with an [`ProviderId::api_key_env_var`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub use_api_key: bool,
    /// The Ollama server of a built-in "Ollama" profile (see [`crate::ollama`]); `None` for every
    /// other profile. Such profiles are derived from the Ollama setting and never saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ollama: Option<OllamaBackend>,
    /// The custom server of a server's profile (see [`crate::custom_server`]); `None` for every
    /// other profile. Such profiles are derived from the server list and never saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_server: Option<CustomServerBackend>,
}

impl AccountProfile {
    /// Whether chats on this profile run on the stored API key.
    pub const fn uses_api_key(&self) -> bool {
        self.use_api_key && self.supports_api_key()
    }

    /// Whether chats on this profile can run on the stored API key instead of its sign-in.
    pub const fn supports_api_key(&self) -> bool {
        self.provider.api_key_env_var().is_some() && !self.is_model_server()
    }

    /// This profile as one chat runs it: `choice` is the chat's own "Use API key" pick and
    /// overrides [`Self::use_api_key`] for that chat only (`None` follows the profile). The
    /// account hint follows the choice, as with [`AgentProfilesConfig::set_profile_uses_api_key`].
    ///
    /// [`AgentProfilesConfig::set_profile_uses_api_key`]: crate::AgentProfilesConfig::set_profile_uses_api_key
    #[must_use]
    pub fn with_api_key_choice(&self, choice: Option<bool>) -> Self {
        let mut profile = self.clone();
        if let Some(use_api_key) = choice.filter(|&c| c != self.use_api_key)
            && self.supports_api_key()
        {
            profile.use_api_key = use_api_key;
            profile.account_hint =
                use_api_key.then(|| crate::credentials::API_KEY_ACCOUNT_LABEL.to_owned());
        }
        profile
    }

    /// Whether chats on this profile run on the user's own model server: the built-in Ollama
    /// profiles and those of custom servers.
    pub const fn is_model_server(&self) -> bool {
        self.ollama.is_some() || self.custom_server.is_some()
    }

    /// Address of the model server this profile runs on, if it is one's.
    pub fn server_url(&self) -> Option<&str> {
        let ollama = self.ollama.as_ref().map(|backend| backend.host.as_str());
        ollama.or_else(|| Some(self.custom_server.as_ref()?.base_url.as_str()))
    }

    /// Whether chats on this profile have no subscription account: no sign-in checks, usage
    /// windows, or quota probes (API-key and model server chats).
    pub const fn skips_account_usage(&self) -> bool {
        self.uses_api_key() || self.is_model_server()
    }
}

/// Available LLM exposed by a provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    /// Provider-specific model identifier passed to RPC requests.
    pub id: String,
    /// Human-readable display label.
    pub display_name: String,
    /// Optional short subtitle or capability note.
    pub description: Option<String>,
    /// Whether the provider marks this as the default model.
    pub is_default: bool,
}

/// Single selectable option inside a dynamic [`ConfigOption`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigOptionChoice {
    /// Raw option value sent back to the agent server.
    pub value: String,
    /// Human-readable choice label.
    pub label: String,
}

/// Dynamic runtime configuration knob exposed by an agent (model, thinking effort, mode, speed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigOption {
    /// Protocol option identifier (e.g. `"model"`, `"thought_level"`, `"mode"`).
    pub id: String,
    /// Semantic category hint for grouping in the composer footer.
    pub category: Option<String>,
    /// Human-readable control label.
    pub label: String,
    /// Currently selected option value.
    pub current_value: String,
    /// Allowed values for this control.
    pub choices: Vec<ConfigOptionChoice>,
}

impl ConfigOption {
    /// Returns `true` if this option represents the provider's active model selector.
    pub fn is_model_option(&self) -> bool {
        self.category.as_deref() == Some("model") || self.id == "model"
    }

    /// Returns `true` if this option is a thinking / reasoning-effort control.
    pub fn is_thought_option(&self) -> bool {
        matches!(
            self.category.as_deref(),
            Some("thought_level" | "thinking" | "reasoning")
        ) || matches!(
            self.id.as_str(),
            "reasoning_effort" | "thought_level" | "thinking" | "effort"
        )
    }

    /// Model and thinking knobs are remembered per provider for future new chats.
    pub fn is_provider_preference(&self) -> bool {
        self.is_model_option() || self.is_thought_option()
    }
}

/// Policy controlling whether tool permission requests prompt the user, auto-decide, or auto-approve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMode {
    /// Prompt the user inline before executing tools and commands.
    #[default]
    Ask,
    /// Automatically approve safe read/edit/test actions inside the workspace, and ask for risky ones.
    Auto,
    /// Automatically approve tool permission requests without prompting.
    AutoApprove,
}

impl ApprovalMode {
    /// Short human-readable label displayed in the composer toolbar.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Ask => "Ask",
            Self::Auto => "Auto",
            Self::AutoApprove => "Full Auto",
        }
    }

    /// Detailed description shown in the approval policy menu.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Ask => "Ask before every tool or command",
            Self::Auto => "Auto-decide: allow safe workspace actions, ask for risky ones",
            Self::AutoApprove => "Full Auto: approve all tool requests without prompting",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ConfigOption;

    #[test]
    fn model_and_thought_options_are_provider_preferences() {
        let by_category = ConfigOption {
            id: String::from("llm_id"),
            category: Some(String::from("model")),
            label: String::from("Model"),
            current_value: String::from("gpt-5"),
            choices: Vec::new(),
        };
        let by_id = ConfigOption {
            id: String::from("model"),
            category: None,
            label: String::from("Model"),
            current_value: String::from("gemini-pro"),
            choices: Vec::new(),
        };
        let effort = ConfigOption {
            id: String::from("reasoning_effort"),
            category: Some(String::from("thought_level")),
            label: String::from("Effort"),
            current_value: String::from("medium"),
            choices: Vec::new(),
        };
        let mode = ConfigOption {
            id: String::from("mode"),
            category: Some(String::from("mode")),
            label: String::from("Mode"),
            current_value: String::from("agent"),
            choices: Vec::new(),
        };
        assert!(by_category.is_model_option());
        assert!(by_id.is_model_option());
        assert!(!effort.is_model_option());
        assert!(effort.is_thought_option());
        assert!(effort.is_provider_preference());
        assert!(by_id.is_provider_preference());
        assert!(!mode.is_provider_preference());
    }
}
