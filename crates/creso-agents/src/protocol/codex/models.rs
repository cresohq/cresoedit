//! Fetching Codex's model list without a chat (`initialize` + `model/list`).

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use super::mapping::parse_codex_models;
use super::transport::{initialize_codex_rpc, spawn};
use crate::{AccountProfile, AgentError, ConfigOption, ConfigOptionChoice, ProbedModels};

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
