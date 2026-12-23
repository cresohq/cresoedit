//! Chats that run on the user's own model server (Ollama or a custom OpenAI-compatible server):
//! getting one ready before its agent starts, and keeping its model picker to the server's
//! models.

use async_channel::Sender;
use tempfile::TempPath;

use crate::custom_server::{self, CustomServerChat};
use crate::hub::SessionLaunchSpec;
use crate::ollama::{OLLAMA_PROFILE_LABEL, fetch_ollama_models, launch, supports_ollama};
use crate::{
    AgentError, AgentEvent, ConfigOption, ConfigOptionChoice, CredentialStore, LocalSessionId,
    ModelInfo, ProviderId,
};

/// The server a chat runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ChatServer {
    /// Ollama at this normalized base URL.
    Ollama(String),
    Custom(CustomServerChat),
}

impl ChatServer {
    /// The value `provider`'s model option uses for the server's model `model`.
    fn option_value(&self, provider: ProviderId, model: &str) -> String {
        match self {
            Self::Ollama(_) => launch::model_option_value(provider, model),
            Self::Custom(_) => custom_server::model_option_value(provider, model),
        }
    }

    /// The server's model behind `provider`'s model option value `value` (inverse of
    /// [`Self::option_value`]).
    fn model_name(&self, provider: ProviderId, value: &str) -> String {
        match self {
            Self::Ollama(_) => launch::model_from_option_value(provider, value),
            Self::Custom(_) => custom_server::model_from_option_value(provider, value),
        }
    }
}

/// A chat that runs on a model server: the server, its models, and the model it starts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ServerChat {
    pub(crate) provider: ProviderId,
    pub(crate) server: ChatServer,
    /// The server's models (IDs are the server's own model names).
    pub(crate) models: Vec<ModelInfo>,
    /// Model the chat runs on (a server's model name): the one it started on, then the last one
    /// the user picked.
    pub(crate) model: String,
}

/// For a chat on a model server's profile: lists the server's models (blocking HTTP, so call it
/// on the session thread) and picks the chat's model. `Ok(None)` for every other chat.
///
/// # Errors
///
/// Returns [`AgentError::Ollama`] or [`AgentError::CustomServer`] when the server cannot be
/// reached or has no models.
pub(crate) fn prepare_chat(
    spec: &SessionLaunchSpec,
    store: Option<&CredentialStore>,
) -> Result<Option<ServerChat>, AgentError> {
    let Some(profile) = spec.profile.as_ref() else {
        return Ok(None);
    };
    // The agent of an SSH project runs on the host, where a server on this computer or network
    // is not reachable under the same address and its models may not exist.
    let is_remote = creso_ssh::RemotePath::parse(&spec.cwd).is_some();
    let (server, models, remembered) = if let Some(backend) = &profile.ollama
        && supports_ollama(spec.provider)
    {
        if is_remote {
            return Err(AgentError::Ollama(String::from(
                "The Ollama account runs on this computer and is not available in SSH projects. Pick another account for this chat.",
            )));
        }
        let models = fetch_ollama_models(&backend.host)?;
        if models.is_empty() {
            return Err(AgentError::Ollama(format!(
                "Ollama at {} has no models installed. Pull one (for example `ollama pull qwen3`), then start the chat again.",
                backend.host
            )));
        }
        let server = ChatServer::Ollama(backend.host.clone());
        (server, models, backend.model.as_deref())
    } else if let Some(backend) = &profile.custom_server
        && custom_server::supports_custom_server(spec.provider)
    {
        if is_remote {
            return Err(AgentError::CustomServer(format!(
                "“{}” is reached from this computer and is not available in SSH projects. Pick another account for this chat.",
                backend.name
            )));
        }
        let chat = CustomServerChat::connect(backend, store)?;
        let models = chat.model_infos();
        (ChatServer::Custom(chat), models, backend.model.as_deref())
    } else {
        return Ok(None);
    };
    let name_of = |value: &str| server.model_name(spec.provider, value);
    let requested = spec.initial_model.as_deref();
    let Some(model) = pick_model(name_of, requested, remembered, &models) else {
        return Ok(None);
    };
    Ok(Some(ServerChat {
        provider: spec.provider,
        server,
        models,
        model,
    }))
}

/// The chat's model: the requested one (a resumed chat's model, or the provider's last pick),
/// else the last model picked in a chat on this server, else the first one. Requested models
/// the server does not have (for example a cloud model) are skipped. `name_of` turns the
/// agent's option value into the server's model name.
pub(crate) fn pick_model(
    name_of: impl Fn(&str) -> String,
    requested: Option<&str>,
    remembered: Option<&str>,
    models: &[ModelInfo],
) -> Option<String> {
    let installed = |wanted: &str| {
        let name = name_of(wanted.trim());
        models.iter().any(|m| m.id == name).then_some(name)
    };
    requested
        .and_then(installed)
        .or_else(|| remembered.and_then(installed))
        .or_else(|| models.first().map(|m| m.id.clone()))
}

impl ServerChat {
    /// `spec` with what an ACP agent needs to run on the server: the provider settings in its
    /// environment and the chat's model as its initial model. Some agents read these settings
    /// from a temporary file, which has to outlive the agent; it never holds the API key.
    ///
    /// # Errors
    ///
    /// Fails when the temporary settings file cannot be written.
    pub(crate) fn launch_spec(
        &self,
        spec: &SessionLaunchSpec,
    ) -> Result<(SessionLaunchSpec, Option<TempPath>), AgentError> {
        let mut patched = spec.clone();
        let (env, file) = match &self.server {
            ChatServer::Ollama(host) => (
                launch::acp_env(self.provider, host, &self.model, &self.models),
                None,
            ),
            ChatServer::Custom(chat) => {
                chat.acp_env(self.provider, &self.model, &spec.extra_env)?
            }
        };
        patched
            .extra_env
            .retain(|(name, _)| !env.iter().any(|(set, _)| set == name));
        patched.extra_env.extend(env);
        patched.initial_model = Some(self.option_value(&self.model));
        Ok((patched, file))
    }

    fn option_value(&self, model: &str) -> String {
        self.server.option_value(self.provider, model)
    }

    fn has_model(&self, value: &str) -> bool {
        let name = self.server.model_name(self.provider, value);
        self.models.iter().any(|m| m.id == name)
    }

    /// The custom server the chat runs on, if it is one.
    pub(crate) const fn custom_server(&self) -> Option<&CustomServerChat> {
        match &self.server {
            ChatServer::Ollama(_) => None,
            ChatServer::Custom(chat) => Some(chat),
        }
    }

    /// Label shown where a chat names its account (the model shows in the model picker).
    pub(crate) fn account_label(&self) -> String {
        self.custom_server()
            .map_or(OLLAMA_PROFILE_LABEL, |chat| &chat.name)
            .to_owned()
    }

    /// The server's models as the agent's model option values.
    pub(crate) fn agent_models(&self) -> Vec<ModelInfo> {
        self.models
            .iter()
            .map(|info| ModelInfo {
                id: self.option_value(&info.id),
                ..info.clone()
            })
            .collect()
    }

    /// The model option the chat shows: only the server's models, with `current` (an agent
    /// option value) selected.
    pub(crate) fn model_option(&self, current: &str) -> ConfigOption {
        ConfigOption {
            id: String::from("model"),
            category: Some(String::from("model")),
            label: String::from("Model"),
            current_value: current.to_owned(),
            choices: self
                .models
                .iter()
                .map(|info| ConfigOptionChoice {
                    value: self.option_value(&info.id),
                    label: info.display_name.clone(),
                })
                .collect(),
        }
    }

    /// Records `value` (the agent's model option value) as the model the chat runs on.
    pub(crate) fn select(&mut self, value: &str) {
        self.model = self.server.model_name(self.provider, value);
    }

    /// Narrows the model option of the session the agent opened to the server's models (see
    /// [`Self::restrict_update`]) and adds the option when the agent reported none.
    pub(crate) fn restrict_options(&self, options: &mut Vec<ConfigOption>) {
        if !options.iter().any(ConfigOption::is_model_option) {
            options.insert(0, self.model_option(&self.option_value(&self.model)));
        }
        self.restrict_update(options);
    }

    /// Narrows the agent's model option to the server's models: other rows (cloud models,
    /// aliases, other providers) are dropped, and the server's models are listed when none of
    /// its rows is one. Options without a model option stay as they are.
    pub(crate) fn restrict_update(&self, options: &mut [ConfigOption]) {
        let fallback = self.option_value(&self.model);
        let Some(option) = options.iter_mut().find(|opt| opt.is_model_option()) else {
            return;
        };
        option
            .choices
            .retain(|choice| self.has_model(&choice.value));
        if option.choices.is_empty() {
            let current = if self.has_model(&option.current_value) {
                option.current_value.clone()
            } else {
                fallback
            };
            *option = self.model_option(&current);
        } else if !option
            .choices
            .iter()
            .any(|choice| choice.value == option.current_value)
        {
            option.current_value = fallback;
        }
    }
}

/// [`prepare_chat`] that reports a failure in the chat (an error, then the exit) and returns
/// `Err` so the caller stops without starting the agent.
pub(crate) fn prepare_or_report(
    local_id: LocalSessionId,
    spec: &SessionLaunchSpec,
    event_tx: &Sender<AgentEvent>,
) -> Result<Option<ServerChat>, ()> {
    let store = CredentialStore::for_user();
    prepare_chat(spec, store.as_ref()).map_err(|err| report_failure(local_id, &err, event_tx))
}

/// Reports in the chat that it cannot start: an error, then the exit.
pub(crate) fn report_failure(
    local_id: LocalSessionId,
    err: &AgentError,
    event_tx: &Sender<AgentEvent>,
) {
    let message = err.to_string();
    let _ = event_tx.send_blocking(AgentEvent::Error { local_id, message });
    let _ = event_tx.send_blocking(AgentEvent::Exited {
        local_id,
        exit_code: None,
    });
}
