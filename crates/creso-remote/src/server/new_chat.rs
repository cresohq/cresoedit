//! New Chat endpoints: starting a chat and the provider's models and thinking levels.

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use creso_agents::ProviderId;
use serde_json::json;

use super::{
    AppRouterState, authenticate, dispatch_command, shutting_down_response, unauthorized_response,
};

#[cfg(test)]
mod tests;
use crate::protocol::{CreateChatRequest, ProviderModelsReply, RemoteCommand};

/// How long a request waits for the provider's CLI to list its models.
const MODELS_TIMEOUT: Duration = Duration::from_secs(45);

pub(super) async fn handle_create_chat(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(req): Json<CreateChatRequest>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::CreateChat {
            workspace_id,
            provider: req.provider,
            profile_id: req.profile_id,
            model_id: req.model_id,
            initial_prompt: req.initial_prompt,
            thinking: req.thinking,
        },
    )
}

/// Models and thinking levels of `provider`. The first request for a provider starts its CLI
/// once on the host; later ones reuse the cached list.
pub(super) async fn handle_provider_models(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, provider)): Path<(String, ProviderId)>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let (reply, result) = ProviderModelsReply::new();
    let sent = state
        .bridge
        .send_command(RemoteCommand::ListProviderModels {
            workspace_id,
            provider,
            reply,
        });
    let (status, error) = match sent {
        Ok(()) => {
            tokio::select! {
                biased;
                () = state.wait_for_shutdown() => return shutting_down_response(),
                outcome = tokio::time::timeout(MODELS_TIMEOUT, result.recv()) => match outcome {
                    Ok(Ok(models)) => return Json(models).into_response(),
                    Ok(Err(_)) => (StatusCode::NOT_FOUND, "Workspace not found"),
                    Err(_) => (
                        StatusCode::GATEWAY_TIMEOUT,
                        "The provider took too long to list its models.",
                    ),
                }
            }
        }
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            "CresoEdit is not reachable.",
        ),
    };
    (status, Json(json!({ "error": error }))).into_response()
}
