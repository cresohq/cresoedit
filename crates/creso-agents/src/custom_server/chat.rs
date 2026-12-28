//! The server side of a chat on a custom server: its address, key, and models.

use serde_json::Value;

use super::launch::ServerEnv;
use super::models::fetch_server_models;
use super::{CustomServerBackend, ServerModel, launch};
use crate::{AgentError, ApiKey, CredentialStore, ModelInfo, ProviderId};

/// A custom server a chat runs on. `Debug` never shows the key (see [`ApiKey`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CustomServerChat {
    /// Name the user gave the server.
    pub(crate) name: String,
    /// Normalized base URL.
    pub(crate) base_url: String,
    pub(crate) key: Option<ApiKey>,
    pub(crate) models: Vec<ServerModel>,
}

impl CustomServerChat {
    /// Reads the server's key from `store` and lists its models. Blocking.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::CustomServer`] with a message for the chat when the key is missing,
    /// the server cannot be used, or it has no models.
    pub(crate) fn connect(
        backend: &CustomServerBackend,
        store: Option<&CredentialStore>,
    ) -> Result<Self, AgentError> {
        let name = &backend.name;
        let key = backend.read_key(store)?;
        let models = fetch_server_models(name, &backend.base_url, key.as_ref())?;
        if models.is_empty() {
            return Err(AgentError::CustomServer(format!(
                "“{name}” offers no models. Load or download one in the server, then start the chat again."
            )));
        }
        Ok(Self {
            name: name.clone(),
            base_url: backend.base_url.clone(),
            key,
            models,
        })
    }

    /// The models as a chat lists them.
    pub(crate) fn model_infos(&self) -> Vec<ModelInfo> {
        self.models
            .iter()
            .map(|model| ModelInfo {
                id: model.id.clone(),
                display_name: model.id.clone(),
                description: None,
                is_default: false,
                efforts: Vec::new(),
                default_effort: None,
            })
            .collect()
    }

    /// `codex app-server` arguments after `app-server` that select this server for a chat that
    /// starts on `model`.
    pub(crate) fn codex_args(&self, model: &str) -> Vec<String> {
        launch::codex_args(self, model)
    }

    /// Environment of a Codex process on this server.
    pub(crate) fn codex_env(&self) -> Vec<(String, String)> {
        launch::key_env(self)
    }

    /// Environment of an ACP agent on this server, starting on `model` and able to switch to
    /// every other one, plus the temporary settings file it names, which has to outlive the
    /// agent. `inherited` is the environment the agent gets besides `CresoEdit`'s own.
    ///
    /// # Errors
    ///
    /// Fails when the settings file cannot be written.
    pub(crate) fn acp_env(
        &self,
        provider: ProviderId,
        model: &str,
        inherited: &[(String, String)],
    ) -> Result<ServerEnv, AgentError> {
        match provider {
            ProviderId::Claude => Ok((launch::claude_env(self, model), None)),
            ProviderId::OpenCode => Ok((launch::opencode_env(self, model), None)),
            ProviderId::Copilot => launch::copilot_env(self, model),
            ProviderId::Qwen => launch::qwen_env(self, model, inherited),
            _ => Ok((Vec::new(), None)),
        }
    }
}

/// What a Codex chat on the custom server `name` shows when the server failed: Codex answers every
/// server error (HTTP 5xx) with a note about high demand at `OpenAI`. `None` for every other
/// notification of `codex app-server`.
pub(crate) fn codex_server_error(name: &str, method: &str, params: &Value) -> Option<String> {
    let error = params.get("error").unwrap_or(params);
    let has = |field: &str, part: &str| {
        let value = error.get(field).and_then(Value::as_str);
        value.is_some_and(|value| value.contains(part))
    };
    let failed = method == "error"
        && (has("message", "high demand")
            || has("codexErrorInfo", "serverOverloaded")
            || has("codexErrorInfo", "internalServerError"));
    failed.then(|| {
        format!(
            "“{name}” could not answer (server error). Its log names the reason. Some models do not accept the system messages Codex sends: try another model, or OpenCode, GitHub Copilot, or Qwen Code with this one."
        )
    })
}

impl CustomServerBackend {
    /// The server's stored API key; `None` for a server without one. Reads the disk.
    ///
    /// # Errors
    ///
    /// Fails when a key should be stored but is missing or cannot be read.
    pub(crate) fn read_key(
        &self,
        store: Option<&CredentialStore>,
    ) -> Result<Option<ApiKey>, AgentError> {
        if !self.has_api_key {
            return Ok(None);
        }
        let key = store.map(|store| store.read_server(&self.id)).transpose()?;
        key.flatten().map(Some).ok_or_else(|| {
            AgentError::CustomServer(format!(
                "The API key of “{}” is missing. Set it again in Settings → Providers.",
                self.name
            ))
        })
    }
}
