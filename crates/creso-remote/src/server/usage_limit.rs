//! REST handler for cancelling a pending usage-limit auto-continue.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::response::Response;

use super::{AppRouterState, SignedIn, dispatch_command, not_found_response};
use crate::protocol::RemoteCommand;

/// Cancels a waiting automatic `continue` scheduled after a usage limit reset.
pub(super) async fn handle_cancel_usage_limit_continue(
    State(state): State<Arc<AppRouterState>>,
    _: SignedIn,
    Path((workspace_id, chat_id)): Path<(String, String)>,
) -> Response {
    let Some(detail) = state.bridge.active_chat_detail(&workspace_id, &chat_id) else {
        return not_found_response("Chat not found");
    };
    if detail.summary.archived || detail.summary.usage_limit_continue_at_secs.is_none() {
        return not_found_response("No waiting continue to cancel");
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::CancelUsageLimitContinue {
            workspace_id,
            chat_id,
        },
    )
}

#[cfg(test)]
mod tests;
