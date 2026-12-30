//! `/api/v1/notifications`: a phone turns its notifications on and off.
//!
//! The phone tells its address and a key of its own. It never talks to our push server itself:
//! what it needs from there, this computer fetches.

use std::sync::Arc;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use tracing::warn;

use super::{AppRouterState, SignedIn, SignedJson, authenticate, unauthorized_response};
use crate::protocol::NotificationKeyResponse;
use crate::push::PushTarget;

pub(super) fn routes() -> Router<Arc<AppRouterState>> {
    Router::new().route(
        "/api/v1/notifications",
        get(handle_key).put(handle_turn_on).delete(handle_turn_off),
    )
}

/// What the phone registers with. Fails when our push server cannot be reached, so that nobody
/// turns on notifications that never come.
async fn handle_key(State(state): State<Arc<AppRouterState>>, _: SignedIn) -> Response {
    let service = state.bridge.push_service();
    let key = tokio::task::spawn_blocking(move || service.google_key()).await;
    match key {
        Ok(Ok(google_key)) => Json(NotificationKeyResponse { google_key }).into_response(),
        failed => {
            warn!(?failed, "The push server is not available");
            let error = "The computer cannot reach the server for notifications. Try again later.";
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "error": error })),
            )
                .into_response()
        }
    }
}

async fn handle_turn_on(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    SignedJson(target): SignedJson<PushTarget>,
) -> Response {
    if !target.is_valid() {
        let error = "This address for notifications is not valid.";
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response();
    }
    set(&state, &headers, Some(target))
}

async fn handle_turn_off(State(state): State<Arc<AppRouterState>>, headers: HeaderMap) -> Response {
    set(&state, &headers, None)
}

fn set(state: &AppRouterState, headers: &HeaderMap, target: Option<PushTarget>) -> Response {
    let Some(device) = authenticate(&state.bridge, headers) else {
        return unauthorized_response();
    };
    match state.bridge.set_push(&device.id, target) {
        Ok(true) => Json(json!({ "ok": true })).into_response(),
        Ok(false) => unauthorized_response(),
        Err(err) => {
            warn!(%err, "Could not save where the notifications of a phone go");
            let error = "The computer could not save this.";
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": error })),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
mod tests;
