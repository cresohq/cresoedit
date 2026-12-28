//! Marking a chat from the Companion.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::response::Response;

use super::{AppRouterState, SignedJson, dispatch_command, not_found_response};
use crate::protocol::{RemoteCommand, SetChatMarkedRequest};

#[cfg(test)]
mod tests;

pub(super) async fn handle_mark_chat(
    State(state): State<Arc<AppRouterState>>,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    SignedJson(request): SignedJson<SetChatMarkedRequest>,
) -> Response {
    if state
        .bridge
        .active_chat_detail(&workspace_id, &chat_id)
        .is_none()
    {
        return not_found_response("Chat not found");
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::SetChatMarked {
            workspace_id,
            chat_id,
            marked: request.marked,
        },
    )
}
