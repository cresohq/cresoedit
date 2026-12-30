//! `POST …/chats/{chat_id}/permission`, `…/plan`, and `…/setup`: answer the request an agent waits
//! for. The response waits for the desktop, so the phone can say when somebody else
//! already answered.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::post;

use super::chat_switch::carry_out;
use super::{AppRouterState, SignedJson, approvals_denied};
use crate::protocol::{
    RemoteCommand, RespondPermissionRequest, RespondPlanRequest, RespondSetupRequest,
};

/// The routes that answer an agent.
pub(super) fn routes() -> Router<Arc<AppRouterState>> {
    Router::new()
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/permission",
            post(handle_respond_permission),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/plan",
            post(handle_respond_plan),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/setup",
            post(handle_respond_setup),
        )
}

async fn handle_respond_permission(
    State(state): State<Arc<AppRouterState>>,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    SignedJson(req): SignedJson<RespondPermissionRequest>,
) -> Response {
    if let Some(resp) = approvals_denied(&state.bridge) {
        return resp;
    }
    carry_out(&state, |reply| RemoteCommand::RespondPermission {
        workspace_id,
        chat_id,
        request_id: req.request_id,
        option_id: req.option_id,
        reply: Some(reply),
    })
    .await
}

async fn handle_respond_plan(
    State(state): State<Arc<AppRouterState>>,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    SignedJson(req): SignedJson<RespondPlanRequest>,
) -> Response {
    if let Some(resp) = approvals_denied(&state.bridge) {
        return resp;
    }
    carry_out(&state, |reply| RemoteCommand::RespondPlan {
        workspace_id,
        chat_id,
        request_id: req.request_id,
        accepted: req.accepted,
        reason: req.reason,
        reply: Some(reply),
    })
    .await
}

async fn handle_respond_setup(
    State(state): State<Arc<AppRouterState>>,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    SignedJson(answer): SignedJson<RespondSetupRequest>,
) -> Response {
    if let Some(resp) = approvals_denied(&state.bridge) {
        return resp;
    }
    carry_out(&state, |reply| RemoteCommand::RespondSetup {
        workspace_id,
        chat_id,
        answer,
        reply: Some(reply),
    })
    .await
}
