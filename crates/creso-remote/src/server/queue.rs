//! REST handlers for queued and scheduled prompt actions.

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use super::{
    AppRouterState, authenticate, dispatch_command, forbidden_response, not_found_response,
    unauthorized_response,
};
use crate::protocol::{
    EditQueuedPromptRequest, QueuedPromptEditError, QueuedPromptEditReply, RemoteCommand,
};

pub(super) async fn handle_edit_queued_prompt(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id, prompt_id)): Path<(String, String, u64)>,
    Json(edit): Json<EditQueuedPromptRequest>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let (reply, result) = QueuedPromptEditReply::new();
    if let Err(err) = state.bridge.send_command(RemoteCommand::EditQueuedPrompt {
        workspace_id,
        chat_id,
        prompt_id,
        edit,
        reply,
    }) {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": err })),
        )
            .into_response();
    }
    let (status, error) = match tokio::time::timeout(Duration::from_secs(5), result.recv()).await {
        Ok(Ok(Ok(()))) => return Json(json!({ "ok": true })).into_response(),
        Ok(Ok(Err(QueuedPromptEditError::Missing))) => (
            StatusCode::NOT_FOUND,
            "This message has already left the queue.",
        ),
        Ok(Ok(Err(QueuedPromptEditError::Changed))) => (
            StatusCode::CONFLICT,
            "The message changed. Reopen it to see the latest text.",
        ),
        Ok(Ok(Err(QueuedPromptEditError::Sending))) => {
            (StatusCode::CONFLICT, "This message is already being sent.")
        }
        Ok(Ok(Err(QueuedPromptEditError::Empty))) => {
            (StatusCode::BAD_REQUEST, "Add a message before saving.")
        }
        _ => (
            StatusCode::SERVICE_UNAVAILABLE,
            "CresoEdit took too long to save the edit. Try again.",
        ),
    };
    (status, Json(json!({ "error": error }))).into_response()
}

pub(super) async fn handle_send_queued_prompt_now(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id, prompt_id)): Path<(String, String, u64)>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let Some(detail) = state.bridge.active_chat_detail(&workspace_id, &chat_id) else {
        return not_found_response("Chat not found");
    };
    if detail.summary.archived || !detail.queue_items.iter().any(|item| item.id == prompt_id) {
        return not_found_response("Message is no longer queued");
    }
    let allow_plan_rejection = state.bridge.allow_approvals();
    if detail.summary.has_pending_plan && !allow_plan_rejection {
        return forbidden_response("Remote approvals are disabled in CresoEdit settings");
    }
    if detail.queue_items.iter().any(|item| item.sending) {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "A queued message is already being sent" })),
        )
            .into_response();
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::SendQueuedPromptNow {
            workspace_id,
            chat_id,
            prompt_id,
            allow_plan_rejection,
        },
    )
}

pub(super) async fn handle_steer_queued_prompt(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id, prompt_id)): Path<(String, String, u64)>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let Some(detail) = state.bridge.active_chat_detail(&workspace_id, &chat_id) else {
        return not_found_response("Chat not found");
    };
    if detail.summary.archived || !detail.queue_items.iter().any(|item| item.id == prompt_id) {
        return not_found_response("Message is no longer queued");
    }
    // A steer is a prompt, so it follows the same approval rule as "Send now".
    if detail.summary.has_pending_plan && !state.bridge.allow_approvals() {
        return forbidden_response("Remote approvals are disabled in CresoEdit settings");
    }
    if !detail.can_steer || detail.queue_items.iter().any(|item| item.sending) {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "The agent can't take this message right now" })),
        )
            .into_response();
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::SteerQueuedPrompt {
            workspace_id,
            chat_id,
            prompt_id,
        },
    )
}

pub(super) async fn handle_send_scheduled_prompt_now(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id, prompt_id)): Path<(String, String, u64)>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let Some(detail) = state.bridge.active_chat_detail(&workspace_id, &chat_id) else {
        return not_found_response("Chat not found");
    };
    if detail.summary.archived
        || !detail
            .scheduled_items
            .iter()
            .any(|item| item.id == prompt_id)
    {
        return not_found_response("Message is no longer scheduled");
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::SendScheduledPromptNow {
            workspace_id,
            chat_id,
            prompt_id,
        },
    )
}

pub(super) async fn handle_remove_scheduled_prompt(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id, prompt_id)): Path<(String, String, u64)>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let Some(detail) = state.bridge.active_chat_detail(&workspace_id, &chat_id) else {
        return not_found_response("Chat not found");
    };
    if detail.summary.archived
        || !detail
            .scheduled_items
            .iter()
            .any(|item| item.id == prompt_id)
    {
        return not_found_response("Message is no longer scheduled");
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::RemoveScheduledPrompt {
            workspace_id,
            chat_id,
            prompt_id,
        },
    )
}
