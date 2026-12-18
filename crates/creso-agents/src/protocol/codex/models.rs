//! Fetching Codex's model list without a chat (`initialize` + `model/list`).

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use super::mapping::parse_codex_models;
use super::transport::{initialize_codex_rpc, spawn};
use crate::hub::SessionLaunchSpec;
use crate::oneshot::oneshot_model_choice;
use crate::{
    AccountProfile, AgentError, ConfigOption, ConfigOptionChoice, ModelInfo, ProbedModels,
    ProviderId,
};

const PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// Reasoning efforts Codex chats offer (value, label).
const EFFORTS: [(&str, &str); 3] = [("low", "Low"), ("medium", "Medium"), ("high", "High")];

/// The reasoning-effort option Codex chats show, with `selected` as its current value.
pub(super) fn codex_effort_option(selected: &str) -> ConfigOption {
    ConfigOption {
        id: String::from("reasoning_effort"),
        category: Some(String::from("thought_level")),
        label: String::from("Effort"),
        current_value: selected.to_owned(),
        choices: EFFORTS
            .iter()
            .map(|(value, label)| ConfigOptionChoice {
                value: (*value).to_owned(),
                label: (*label).to_owned(),
            })
            .collect(),
    }
}

/// Lists the models (and the effort option) Codex offers for the account in `profile`.
///
/// # Errors
///
/// Returns [`AgentError`] when `codex app-server` cannot be started or does not answer.
pub(crate) fn probe_codex_models(
    binary: &Path,
    profile: Option<&AccountProfile>,
    cwd: &Path,
) -> Result<ProbedModels, AgentError> {
    let (rpc, _rx) = spawn(binary, cwd, profile, &[])?;
    if let Err(err) = initialize_codex_rpc(&rpc, PROBE_TIMEOUT) {
        rpc.shutdown();
        return Err(err);
    }
    let list = rpc.call("model/list", &json!({}), PROBE_TIMEOUT);
    rpc.shutdown();
    Ok(ProbedModels {
        models: parse_codex_models(&list?),
        thought_options: vec![codex_effort_option("medium")],
    })
}

/// The model a new or resumed session starts on.
pub(super) fn initial_codex_model(spec: &SessionLaunchSpec, models: &[ModelInfo]) -> String {
    if spec.oneshot_text {
        return oneshot_model_choice(ProviderId::Codex, spec.initial_model.as_deref(), models)
            .unwrap_or_default();
    }
    spec.initial_model
        .as_deref()
        .map(str::trim)
        .filter(|wanted| !wanted.is_empty())
        .filter(|wanted| models.is_empty() || models.iter().any(|m| m.id == *wanted))
        .map(ToOwned::to_owned)
        .or_else(|| {
            models
                .iter()
                .find(|m| m.is_default)
                .or_else(|| models.first())
                .map(|m| m.id.clone())
        })
        .unwrap_or_default()
}

/// The options a Codex chat shows: the model (when any are known) and the reasoning effort.
pub(super) fn build_codex_config_options(
    models: &[ModelInfo],
    selected_model: &str,
    selected_effort: &str,
) -> Vec<ConfigOption> {
    let mut options = Vec::new();
    if !models.is_empty() {
        options.push(ConfigOption {
            id: String::from("model"),
            category: Some(String::from("model")),
            label: String::from("Model"),
            current_value: selected_model.to_owned(),
            choices: models
                .iter()
                .map(|m| ConfigOptionChoice {
                    value: m.id.clone(),
                    label: m.display_name.clone(),
                })
                .collect(),
        });
    }
    options.push(codex_effort_option(selected_effort));
    options
}
