//! The installed models of an Ollama server (`GET /api/tags`).

use std::io::Read as _;
use std::time::Duration;

use serde_json::Value;

use crate::{AgentError, ModelInfo};

/// How long the model list may take. Ollama answers it from disk, so a slow answer means the
/// host is wrong or unreachable.
const TAGS_TIMEOUT: Duration = Duration::from_secs(4);
/// Upper bound for the response body (thousands of models fit).
const MAX_TAGS_BYTES: u64 = 4 * 1024 * 1024;

/// Lists the models installed on the Ollama server at `host` (a normalized base URL).
/// Blocking: call it off the UI thread.
///
/// # Errors
///
/// Returns [`AgentError::Ollama`] with a message for the chat when the server cannot be reached
/// or answers with something other than a model list.
pub fn fetch_ollama_models(host: &str) -> Result<Vec<ModelInfo>, AgentError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TAGS_TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into();
    let url = format!("{host}/api/tags");
    let unreachable = || {
        AgentError::Ollama(format!(
            "Ollama is not reachable at {host}. Start it (for example with `ollama serve`) or check the host in Settings → Providers."
        ))
    };
    let response = agent
        .get(&url)
        .header("User-Agent", "CresoEdit")
        .call()
        .map_err(|_| unreachable())?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(AgentError::Ollama(format!(
            "Ollama at {host} answered the model list with HTTP {status}."
        )));
    }
    let mut body = String::new();
    response
        .into_body()
        .into_reader()
        .take(MAX_TAGS_BYTES)
        .read_to_string(&mut body)
        .map_err(|_| unreachable())?;
    let value: Value = serde_json::from_str(&body).map_err(|_| {
        AgentError::Ollama(format!(
            "The server at {host} did not answer like Ollama. Check the host in Settings → Providers."
        ))
    })?;
    Ok(parse_ollama_tags(&value))
}

/// Models in a `/api/tags` response, in the server's order, without duplicates or empty names.
pub fn parse_ollama_tags(value: &Value) -> Vec<ModelInfo> {
    let mut models: Vec<ModelInfo> = Vec::new();
    let entries = value
        .get("models")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    for entry in entries {
        let Some(name) = entry
            .get("name")
            .or_else(|| entry.get("model"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        if models.iter().any(|model| model.id == name) {
            continue;
        }
        let description = entry
            .pointer("/details/parameter_size")
            .and_then(Value::as_str)
            .filter(|size| !size.trim().is_empty())
            .map(|size| format!("{} · Ollama", size.trim()));
        models.push(ModelInfo {
            id: name.to_owned(),
            display_name: name.to_owned(),
            description,
            is_default: false,
        });
    }
    models
}
