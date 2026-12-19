//! REST handlers for stopping an agent's background task and cancelling its wake-up.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use super::{
    AppRouterState, authenticate, dispatch_command, not_found_response, unauthorized_response,
};
use crate::protocol::{RemoteCommand, StopBackgroundTaskRequest};

/// Sends the same stop request as the desktop strip's Stop button. The task leaves the chat when
/// the agent reports it stopped.
pub(super) async fn handle_stop_background_task(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    Json(req): Json<StopBackgroundTaskRequest>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let Some(detail) = state.bridge.active_chat_detail(&workspace_id, &chat_id) else {
        return not_found_response("Chat not found");
    };
    let Some(task) = detail
        .background_tasks
        .iter()
        .find(|task| task.id == req.task_id)
    else {
        return not_found_response("This background task has already ended.");
    };
    if !task.can_stop {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "The agent cannot stop this task." })),
        )
            .into_response();
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::StopBackgroundTask {
            workspace_id,
            chat_id,
            task_id: req.task_id,
        },
    )
}

/// Cancels the chat's pending wake-up, like the desktop strip's Stop button next to it.
pub(super) async fn handle_cancel_wakeup(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let Some(detail) = state.bridge.active_chat_detail(&workspace_id, &chat_id) else {
        return not_found_response("Chat not found");
    };
    if detail.summary.background_wakeup.is_none() {
        return not_found_response("This wake-up has already fired or was cancelled.");
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::CancelWakeup {
            workspace_id,
            chat_id,
        },
    )
}

#[cfg(test)]
mod tests;
