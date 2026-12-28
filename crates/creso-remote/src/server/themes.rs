//! `GET /api/v1/themes`: the themes installed in CresoEdit, for choosing one on the phone.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};

use super::{AppRouterState, SignedIn};
use crate::protocol::ThemeListResponse;

pub(super) async fn handle_themes(
    State(state): State<Arc<AppRouterState>>,
    _: SignedIn,
) -> Response {
    Json(ThemeListResponse {
        themes: state.bridge.themes().as_ref().clone(),
    })
    .into_response()
}
