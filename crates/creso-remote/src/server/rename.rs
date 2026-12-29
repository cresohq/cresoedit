//! Renaming a chat from the phone.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use super::{AppRouterState, SignedJson, dispatch_command, not_found_response};
use crate::protocol::{RemoteCommand, RenameChatRequest};

#[cfg(test)]
mod tests;

pub(super) async fn handle_rename_chat(
    State(state): State<Arc<AppRouterState>>,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    SignedJson(request): SignedJson<RenameChatRequest>,
) -> Response {
    if state
        .bridge
        .active_chat_detail(&workspace_id, &chat_id)
        .is_none()
    {
        return not_found_response("Chat not found");
    }
    if request.title.trim().is_empty() {
        let error = json!({ "error": "The title must not be empty." });
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::RenameChat {
            workspace_id,
            chat_id,
            title: request.title,
        },
    )
}
