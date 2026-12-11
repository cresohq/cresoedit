//! REST handlers for queued and scheduled prompt actions.

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use super::{
    AppRouterState, approvals_denied, authenticate, dispatch_command, not_found_response,
    shutting_down_response, unauthorized_response,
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
    let command = RemoteCommand::EditQueuedPrompt {
        workspace_id,
        chat_id,
        prompt_id,
        edit,
        reply,
    };
    await_queued_prompt_reply(
        &state,
        command,
        result,
        "CresoEdit took too long to save the edit. Try again.",
    )
    .await
}

pub(super) async fn handle_remove_queued_prompt(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id, prompt_id)): Path<(String, String, u64)>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let (reply, result) = QueuedPromptEditReply::new();
    let command = RemoteCommand::RemoveQueuedPrompt {
        workspace_id,
        chat_id,
        prompt_id,
        reply,
    };
    await_queued_prompt_reply(
        &state,
        command,
        result,
        "CresoEdit took too long to remove the message. Try again.",
    )
    .await
}

/// Sends a queued-prompt command to the host and answers with the host's result, or with
/// `timeout_error` when the host does not answer in time.
async fn await_queued_prompt_reply(
    state: &AppRouterState,
    command: RemoteCommand,
    result: async_channel::Receiver<Result<(), QueuedPromptEditError>>,
    timeout_error: &'static str,
) -> Response {
    if let Err(err) = state.bridge.send_command(command) {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": err })),
        )
            .into_response();
    }
    let (status, error) = tokio::select! {
        biased;
        () = state.wait_for_shutdown() => return shutting_down_response(),
        outcome = tokio::time::timeout(Duration::from_secs(5), result.recv()) => match outcome {
            Ok(Ok(Ok(()))) => return Json(json!({ "ok": true })).into_response(),
            Ok(Ok(Err(err))) => queued_prompt_error(err),
            _ => (StatusCode::SERVICE_UNAVAILABLE, timeout_error),
        }
    };
    (status, Json(json!({ "error": error }))).into_response()
}

const fn queued_prompt_error(err: QueuedPromptEditError) -> (StatusCode, &'static str) {
    match err {
        QueuedPromptEditError::Missing => (
            StatusCode::NOT_FOUND,
            "This message has already left the queue.",
        ),
        QueuedPromptEditError::Changed => (
            StatusCode::CONFLICT,
            "The message changed. Reopen it to see the latest text.",
        ),
        QueuedPromptEditError::Sending => {
            (StatusCode::CONFLICT, "This message is already being sent.")
        }
        QueuedPromptEditError::Empty => (StatusCode::BAD_REQUEST, "Add a message before saving."),
    }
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
    let denied = approvals_denied(&state.bridge);
    let allow_plan_rejection = denied.is_none();
    if detail.summary.has_pending_plan
        && let Some(resp) = denied
    {
        return resp;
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
    if detail.summary.has_pending_plan
        && let Some(resp) = approvals_denied(&state.bridge)
    {
        return resp;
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
