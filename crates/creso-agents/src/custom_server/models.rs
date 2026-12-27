//! What a server offers: its models (`GET /v1/models`) and whether it has the Responses API and
//! the Anthropic Messages API.

use serde_json::Value;

use super::url::anthropic_root;
use crate::{AgentError, ApiKey, server_http};

/// A model a server offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerModel {
    /// The server's name for the model.
    pub id: String,
    /// Size of the model's context window in tokens, when the server tells it.
    pub context_window: Option<u32>,
}

/// What a check of a server found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerCheck {
    /// Chat models the server offers, in its order.
    pub models: Vec<ServerModel>,
    /// Whether the server has the Responses API; `None` when its answer did not tell.
    pub responses_api: Option<bool>,
    /// Whether the server has the Anthropic Messages API; `None` when its answer did not tell.
    pub messages_api: Option<bool>,
}

/// Lists the models of the server `name` at `base_url` (a normalized base URL) and finds out
/// which APIs it has, without generating anything.
///
/// Blocking: call it off the UI thread.
///
/// # Errors
///
/// Returns [`AgentError::CustomServer`] with a readable reason when the server cannot be used.
pub fn check_server(
    name: &str,
    base_url: &str,
    key: Option<&ApiKey>,
) -> Result<ServerCheck, AgentError> {
    let models = fetch_server_models(name, base_url, key)?;
    // A request without a model and input is refused right away by servers that know the endpoint.
    let has_endpoint = |url: &str| {
        let (status, body) = server_http::post_json(url, key.map(ApiKey::expose), "{}")?;
        endpoint_support(status, &body)
    };
    Ok(ServerCheck {
        models,
        responses_api: has_endpoint(&format!("{base_url}/responses")),
        // The address Claude Code asks.
        messages_api: has_endpoint(&format!("{}/v1/messages", anthropic_root(base_url))),
    })
}

/// Lists the models of the server `name` at `base_url`. Blocking: call it off the UI thread.
///
/// # Errors
///
/// Returns [`AgentError::CustomServer`] with a message for the user when the server cannot be
/// reached, refuses the key, or answers with something other than a model list. The message
/// never holds the key.
pub(super) fn fetch_server_models(
    name: &str,
    base_url: &str,
    key: Option<&ApiKey>,
) -> Result<Vec<ServerModel>, AgentError> {
    let fail = |message: String| Err(AgentError::CustomServer(message));
    let url = format!("{base_url}/models");
    let Some((status, body)) = server_http::get(&url, key.map(ApiKey::expose)) else {
        return fail(format!(
            "“{name}” is not reachable at {base_url}. Start the server or check its address in Settings → Providers."
        ));
    };
    match status {
        200..300 => {}
        401 | 403 if key.is_some() => {
            return fail(format!(
                "“{name}” refused the API key. Set a new one in Settings → Providers."
            ));
        }
        401 | 403 => {
            return fail(format!(
                "“{name}” needs an API key. Set it in Settings → Providers."
            ));
        }
        _ => {
            return fail(format!(
                "“{name}” answered the model list at {url} with HTTP {status}. Check the address; it usually ends in /v1."
            ));
        }
    }
    serde_json::from_str::<Value>(&body)
        .ok()
        .as_ref()
        .and_then(parse_server_models)
        .map_or_else(
            || {
                fail(format!(
                    "The server at {base_url} did not answer with a model list. Check the address; it usually ends in /v1."
                ))
            },
            Ok,
        )
}

/// Chat models in a `/v1/models` response, in the server's order, without duplicates or empty
/// names. `None` when it is not a model list.
pub fn parse_server_models(value: &Value) -> Option<Vec<ServerModel>> {
    let mut models: Vec<ServerModel> = Vec::new();
    for entry in value.get("data")?.as_array()? {
        let Some(id) = entry
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty() && !is_embedding_model(id))
        else {
            continue;
        };
        if models.iter().any(|model| model.id == id) {
            continue;
        }
        models.push(ServerModel {
            id: id.to_owned(),
            context_window: context_window(entry),
        });
    }
    Some(models)
}

/// LM Studio lists embedding models next to the chat models and names them like this.
fn is_embedding_model(id: &str) -> bool {
    id.starts_with("text-embedding-")
}

/// The context window of a model list entry. It is not part of `OpenAI`'s format: llama.cpp
/// reports the size it runs with, vLLM its limit, gateways a `context_length`.
fn context_window(entry: &Value) -> Option<u32> {
    ["/meta/n_ctx", "/max_model_len", "/context_length"]
        .into_iter()
        .filter_map(|pointer| entry.pointer(pointer)?.as_u64())
        .find_map(|tokens| u32::try_from(tokens).ok().filter(|&tokens| tokens > 0))
}

/// Whether the answer to an empty `POST` to an endpoint shows that the server knows the endpoint;
/// `None` when it does not tell (for example a refused key).
pub(super) fn endpoint_support(status: u16, body: &str) -> Option<bool> {
    let body = body.to_lowercase();
    match status {
        // LM Studio answers unknown endpoints with 200 and this error.
        200..300 => Some(!body.contains("unexpected endpoint")),
        400 | 422 => Some(true),
        // llama.cpp answers `/v1/messages` with 500 and "'messages' is required".
        500 if body.contains("is required") => Some(true),
        // Some servers answer 404 to a model they do not have.
        404 => Some(body.contains("model")),
        405 | 501 => Some(false),
        _ => None,
    }
}
