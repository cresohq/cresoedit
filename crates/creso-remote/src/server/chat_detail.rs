use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::json;
use tracing::warn;

use super::{
    AppRouterState, authenticate, dispatch_command, not_found_response, shutting_down_response,
    unauthorized_response,
};
use crate::live::SentChat;
use crate::protocol::{ArchiveRestoreReply, ChatDetailDto, RemoteCommand};
use crate::state::RemoteBridge;

#[cfg(test)]
pub(super) mod tests;

/// Routes of the actions a chat offers in the Companion's list: archive, restore, and mark.
pub(super) fn list_action_routes() -> Router<Arc<AppRouterState>> {
    Router::new()
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/restore",
            post(handle_restore_chat),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/archive",
            post(handle_archive_chat),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/mark",
            post(super::mark::handle_mark_chat),
        )
}

/// Query of the chat detail route.
#[derive(Debug, serde::Deserialize)]
pub(super) struct ChatDetailQuery {
    /// Present when the client goes on to follow the chat over the WebSocket.
    live: Option<String>,
}

/// A chat detail with the ID to follow it from (`watch_chat`).
#[derive(Debug, serde::Serialize)]
struct LiveChatDetail {
    #[serde(flatten)]
    detail: ChatDetailDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    live_base: Option<String>,
}

fn active_detail_response(
    bridge: &RemoteBridge,
    workspace_id: &str,
    chat_id: &str,
    query: &ChatDetailQuery,
) -> Option<Response> {
    let detail = bridge.active_chat_detail(workspace_id, chat_id)?;
    let live_base = query
        .live
        .as_ref()
        .and_then(|_| SentChat::new(detail.clone()).ok())
        .and_then(|chat| bridge.remember_live_base(workspace_id, chat_id, chat));
    Some(Json(LiveChatDetail { detail, live_base }).into_response())
}

pub(super) async fn handle_chat_detail(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    Query(query): Query<ChatDetailQuery>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    if let Some(resp) = active_detail_response(&state.bridge, &workspace_id, &chat_id, &query) {
        return resp;
    }
    let Some((cwd, chat)) = state.bridge.archived_chat(&workspace_id, &chat_id) else {
        return not_found_response("Chat not found");
    };

    let transcript = chat.transcript;
    let source = transcript.clone();
    let loaded = tokio::select! {
        biased;
        () = state.wait_for_shutdown() => return shutting_down_response(),
        loaded = tokio::task::spawn_blocking(move || source.load_for_workspace(&cwd)) => loaded,
    };
    if let Some(resp) = active_detail_response(&state.bridge, &workspace_id, &chat_id, &query) {
        return resp;
    }
    if !state
        .bridge
        .archived_chat(&workspace_id, &chat_id)
        .is_some_and(|(_, current)| current.transcript.same_version(&transcript))
    {
        return not_found_response("Chat not found");
    }
    match loaded {
        Ok(Ok(stored)) => Json(ChatDetailDto {
            summary: chat.summary,
            messages: stored.messages,
            usage: stored.usage,
            usage_limits: Vec::new(),
            models: Vec::new(),
            config_options: Vec::new(),
            pending_permission: None,
            pending_plan: None,
            queued_prompts: Vec::new(),
            queue_items: Vec::new(),
            scheduled_items: Vec::new(),
            connecting_prompt_id: None,
            offers_steering: false,
            can_steer: false,
            background_tasks: Vec::new(),
            supports_images: None,
            approval_mode: None,
            switch: None,
        })
        .into_response(),
        error => {
            warn!(%chat_id, ?error, "Could not read archived chat detail");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "Could not load archived chat" })),
            )
                .into_response()
        }
    }
}

async fn handle_restore_chat(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    if state
        .bridge
        .archived_chat(&workspace_id, &chat_id)
        .is_none()
    {
        return not_found_response("Chat not found");
    }
    let (reply, result) = ArchiveRestoreReply::new();
    let (status, error) = match state
        .bridge
        .send_command(RemoteCommand::RestoreArchivedChat {
            workspace_id,
            chat_id,
            reply: Some(reply),
        }) {
        Ok(()) => {
            tokio::select! {
                biased;
                () = state.wait_for_shutdown() => return shutting_down_response(),
                outcome = tokio::time::timeout(Duration::from_secs(90), result.recv()) => match outcome {
                    Ok(Ok(Ok(()))) => {
                        return (StatusCode::ACCEPTED, Json(json!({ "ok": true }))).into_response();
                    }
                    Ok(Ok(Err(err))) => (StatusCode::CONFLICT, err),
                    _ => (
                        StatusCode::SERVICE_UNAVAILABLE,
                        String::from("CresoEdit took too long to restore the chat."),
                    ),
                }
            }
        }
        Err(err) => (StatusCode::SERVICE_UNAVAILABLE, err),
    };
    (status, Json(json!({ "error": error }))).into_response()
}

async fn handle_archive_chat(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::ArchiveChat {
            workspace_id,
            chat_id,
        },
    )
}
