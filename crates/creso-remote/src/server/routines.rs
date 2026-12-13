//! `GET /api/v1/workspaces/{id}/routines`: the workspace's routines, read-only. Answers 404 when
//! Routines is off on the desktop or the workspace has not sent any.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};

use super::{AppRouterState, authenticate, not_found_response, unauthorized_response};
use crate::routines::RoutinesResponse;

pub(super) async fn handle_routines(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    state.bridge.routines(&workspace_id).map_or_else(
        || not_found_response("Routines are off for this workspace"),
        |routines| Json(RoutinesResponse { routines }).into_response(),
    )
}
