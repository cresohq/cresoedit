//! Getting a chat on an Ollama profile ready before its agent starts, and keeping its model
//! picker to the installed models.

use async_channel::Sender;

use super::launch::{acp_env, model_from_option_value, model_option_value};
use super::{OLLAMA_PROFILE_LABEL, fetch_ollama_models, supports_ollama};
use crate::hub::SessionLaunchSpec;
use crate::{
    AgentError, AgentEvent, ConfigOption, ConfigOptionChoice, LocalSessionId, ModelInfo, ProviderId,
};

/// A chat that runs on Ollama: the server, its installed models, and the model it starts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OllamaChat {
    pub(crate) provider: ProviderId,
    /// Normalized base URL.
    pub(crate) host: String,
    /// Installed models (IDs are Ollama model names).
    pub(crate) models: Vec<ModelInfo>,
    /// Model the chat runs on (an Ollama model name): the one it started on, then the last one
    /// the user picked.
    pub(crate) model: String,
}

/// For a chat on a built-in Ollama profile: lists the installed models (blocking HTTP, so call
/// it on the session thread) and picks the chat's model. `Ok(None)` for every other chat.
///
/// # Errors
///
/// Returns [`AgentError::Ollama`] when Ollama cannot be reached or has no models.
pub(crate) fn prepare_chat(spec: &SessionLaunchSpec) -> Result<Option<OllamaChat>, AgentError> {
    let Some(backend) = spec.profile.as_ref().and_then(|p| p.ollama.as_ref()) else {
        return Ok(None);
    };
    if !supports_ollama(spec.provider) {
        return Ok(None);
    }
    // The agent of an SSH project runs on the host, where this Ollama server is not reachable
    // under the same address and the installed models listed here may not exist.
    if creso_ssh::RemotePath::parse(&spec.cwd).is_some() {
        return Err(AgentError::Ollama(String::from(
            "The Ollama account runs on this computer and is not available in SSH projects. Pick another account for this chat.",
        )));
    }
    let models = fetch_ollama_models(&backend.host)?;
    let model = pick_model(
        spec.provider,
        spec.initial_model.as_deref(),
        backend.model.as_deref(),
        &models,
    )
    .ok_or_else(|| {
        AgentError::Ollama(format!(
            "Ollama at {} has no models installed. Pull one (for example `ollama pull qwen3`), then start the chat again.",
            backend.host
        ))
    })?;
    Ok(Some(OllamaChat {
        provider: spec.provider,
        host: backend.host.clone(),
        models,
        model,
    }))
}

/// The chat's model: the requested one (a resumed chat's model, or the provider's last pick),
/// else the last model picked in an Ollama chat, else the first installed one. Requested
/// models that are not installed (for example a cloud model) are skipped.
pub(crate) fn pick_model(
    provider: ProviderId,
    requested: Option<&str>,
    remembered: Option<&str>,
    models: &[ModelInfo],
) -> Option<String> {
    let installed = |wanted: &str| {
        let name = model_from_option_value(provider, wanted.trim());
        models.iter().any(|m| m.id == name).then_some(name)
    };
    requested
        .and_then(installed)
        .or_else(|| remembered.and_then(installed))
        .or_else(|| models.first().map(|m| m.id.clone()))
}

impl OllamaChat {
    /// `spec` with what an ACP agent needs to run on Ollama: the provider settings in its
    /// environment and the chat's model as its initial model.
    pub(crate) fn launch_spec(&self, spec: &SessionLaunchSpec) -> SessionLaunchSpec {
        let mut patched = spec.clone();
        let env = acp_env(self.provider, &self.host, &self.model, &self.models);
        patched
            .extra_env
            .retain(|(name, _)| !env.iter().any(|(set, _)| set == name));
        patched.extra_env.extend(env);
        patched.initial_model = Some(model_option_value(self.provider, &self.model));
        patched
    }

    /// Label shown where a chat names its account (the model shows in the model picker).
    pub(crate) fn account_label() -> String {
        OLLAMA_PROFILE_LABEL.to_owned()
    }

    /// The installed models as the agent's model option values.
    pub(crate) fn agent_models(&self) -> Vec<ModelInfo> {
        self.models
            .iter()
            .map(|info| ModelInfo {
                id: model_option_value(self.provider, &info.id),
                ..info.clone()
            })
            .collect()
    }

    /// The model option the chat shows: only the installed models, with `current` (an agent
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
                    value: model_option_value(self.provider, &info.id),
                    label: info.display_name.clone(),
                })
                .collect(),
        }
    }

    /// Records `value` (the agent's model option value) as the model the chat runs on.
    pub(crate) fn select(&mut self, value: &str) {
        self.model = model_from_option_value(self.provider, value);
    }

    /// Narrows the model option of the session the agent opened to the installed models (see
    /// [`Self::restrict_update`]) and adds the option when the agent reported none.
    pub(crate) fn restrict_options(&self, options: &mut Vec<ConfigOption>) {
        if !options.iter().any(ConfigOption::is_model_option) {
            let current = model_option_value(self.provider, &self.model);
            options.insert(0, self.model_option(&current));
        }
        self.restrict_update(options);
    }

    /// Narrows the agent's model option to the installed models: other rows (cloud models,
    /// aliases, other providers) are dropped, and the installed models are listed when none of
    /// its rows is one. Options without a model option stay as they are.
    pub(crate) fn restrict_update(&self, options: &mut [ConfigOption]) {
        let fallback = model_option_value(self.provider, &self.model);
        let Some(option) = options.iter_mut().find(|opt| opt.is_model_option()) else {
            return;
        };
        let is_installed = |value: &str| {
            let name = model_from_option_value(self.provider, value);
            self.models.iter().any(|m| m.id == name)
        };
        option.choices.retain(|choice| is_installed(&choice.value));
        if option.choices.is_empty() {
            let current = if is_installed(&option.current_value) {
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
) -> Result<Option<OllamaChat>, ()> {
    prepare_chat(spec).map_err(|err| {
        let message = err.to_string();
        let _ = event_tx.send_blocking(AgentEvent::Error { local_id, message });
        let _ = event_tx.send_blocking(AgentEvent::Exited {
            local_id,
            exit_code: None,
        });
    })
}
