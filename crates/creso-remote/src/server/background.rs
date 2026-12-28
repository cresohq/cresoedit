//! REST handlers for stopping an agent's background task and cancelling its wake-up.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use super::{AppRouterState, SignedIn, SignedJson, dispatch_command, not_found_response};
use crate::protocol::{RemoteCommand, StopBackgroundTaskRequest};

/// Sends the same stop request as the desktop strip's Stop button. The task leaves the chat when
/// the agent reports it stopped.
pub(super) async fn handle_stop_background_task(
    State(state): State<Arc<AppRouterState>>,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    SignedJson(req): SignedJson<StopBackgroundTaskRequest>,
) -> Response {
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
    _: SignedIn,
    Path((workspace_id, chat_id)): Path<(String, String)>,
) -> Response {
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
