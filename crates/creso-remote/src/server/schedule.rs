//! REST handler that plans a prompt for later (`POST .../chats/{chat_id}/scheduled`).

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use super::{AppRouterState, SignedJson, forbidden_response, mentions, shutting_down_response};
use crate::protocol::{
    RemoteCommand, SchedulePromptError, SchedulePromptReply, SchedulePromptRequest,
};

pub(super) async fn handle_schedule_prompt(
    State(state): State<Arc<AppRouterState>>,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    SignedJson(request): SignedJson<SchedulePromptRequest>,
) -> Response {
    if !state.bridge.planned_messages_enabled() {
        return forbidden_response(&SchedulePromptError::Disabled.message());
    }
    let chat_open = state
        .bridge
        .active_chat_detail(&workspace_id, &chat_id)
        .is_some_and(|detail| !detail.summary.archived);
    if !chat_open {
        return error_response(&SchedulePromptError::Missing);
    }
    if let Err(err) = request.validate(SystemTime::now()) {
        return error_response(&err);
    }
    if let Err(err) = mentions::check(&state.bridge, &workspace_id, &request.mentions).await {
        return error_response(&SchedulePromptError::Mention(err));
    }
    let (reply, result) = SchedulePromptReply::new();
    let command = RemoteCommand::SchedulePrompt {
        workspace_id,
        chat_id,
        request,
        reply,
    };
    if let Err(err) = state.bridge.send_command(command) {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": err })),
        )
            .into_response();
    }
    tokio::select! {
        biased;
        () = state.wait_for_shutdown() => shutting_down_response(),
        outcome = tokio::time::timeout(Duration::from_secs(5), result.recv()) => match outcome {
            Ok(Ok(Ok(()))) => Json(json!({ "ok": true })).into_response(),
            Ok(Ok(Err(err))) => error_response(&err),
            // The host dropped the request without answering: the chat or workspace is gone.
            Ok(Err(_)) => error_response(&SchedulePromptError::Missing),
            Err(_) => (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "error": "CresoEdit took too long to plan the message. Try again." })),
            )
                .into_response(),
        }
    }
}

fn error_response(err: &SchedulePromptError) -> Response {
    let status = match err {
        SchedulePromptError::Missing => StatusCode::NOT_FOUND,
        SchedulePromptError::Disabled => StatusCode::FORBIDDEN,
        SchedulePromptError::Empty
        | SchedulePromptError::InvalidTime
        | SchedulePromptError::Mention(_) => StatusCode::BAD_REQUEST,
    };
    (status, Json(json!({ "error": err.message() }))).into_response()
}
