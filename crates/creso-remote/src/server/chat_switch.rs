//! `POST …/chats/{chat_id}/account` and `POST …/chats/{chat_id}/provider`: continue a chat on
//! another account (or on the stored API key) or with another provider. The response waits for
//! the desktop, so the phone can say why a switch was refused.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::json;

use super::{
    AppRouterState, authenticate, not_found_response, shutting_down_response, unauthorized_response,
};
use crate::protocol::{
    ChatSwitchReply, RemoteCommand, SwitchChatAccountRequest, SwitchChatProviderRequest,
};

/// How long a request waits for the desktop to apply the switch.
const SWITCH_TIMEOUT: Duration = Duration::from_secs(30);

/// The account and provider switch routes.
pub(super) fn routes() -> Router<Arc<AppRouterState>> {
    Router::new()
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/account",
            post(handle_switch_account),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/provider",
            post(handle_switch_provider),
        )
}

async fn handle_switch_account(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    Json(req): Json<SwitchChatAccountRequest>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let switch = match req.validate() {
        Ok(switch) => switch,
        Err(message) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": message }))).into_response();
        }
    };
    run_switch(&state, &workspace_id, &chat_id, |reply| {
        RemoteCommand::SwitchChatAccount {
            workspace_id: workspace_id.clone(),
            chat_id: chat_id.clone(),
            switch,
            reply,
        }
    })
    .await
}

async fn handle_switch_provider(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    Json(req): Json<SwitchChatProviderRequest>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    run_switch(&state, &workspace_id, &chat_id, |reply| {
        RemoteCommand::SwitchChatProvider {
            workspace_id: workspace_id.clone(),
            chat_id: chat_id.clone(),
            provider: req.provider,
            reply,
        }
    })
    .await
}

/// Sends the command built by `command` for an open chat and answers with its outcome.
async fn run_switch(
    state: &AppRouterState,
    workspace_id: &str,
    chat_id: &str,
    command: impl FnOnce(ChatSwitchReply) -> RemoteCommand,
) -> Response {
    if state
        .bridge
        .active_chat_detail(workspace_id, chat_id)
        .is_none()
    {
        return not_found_response("Chat not found");
    }
    let (reply, result) = ChatSwitchReply::new();
    let (status, error) = match state.bridge.send_command(command(reply)) {
        Ok(()) => {
            tokio::select! {
                biased;
                () = state.wait_for_shutdown() => return shutting_down_response(),
                outcome = tokio::time::timeout(SWITCH_TIMEOUT, result.recv()) => match outcome {
                    Ok(Ok(Ok(()))) => {
                        return (StatusCode::ACCEPTED, Json(json!({ "ok": true }))).into_response();
                    }
                    Ok(Ok(Err(err))) => (StatusCode::CONFLICT, err),
                    _ => (
                        StatusCode::SERVICE_UNAVAILABLE,
                        String::from("CresoEdit did not answer the switch in time."),
                    ),
                }
            }
        }
        Err(err) => (StatusCode::SERVICE_UNAVAILABLE, err),
    };
    (status, Json(json!({ "error": error }))).into_response()
}
