//! `GET /api/v1/usage` and `POST /api/v1/usage/refresh`: usage limits of every agent account.
//! Both answer at once with what the desktop knows; accounts still being read are marked
//! `refreshing`, and the phone asks again while it shows them.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;

use super::{AppRouterState, authenticate, shutting_down_response, unauthorized_response};
use crate::protocol::RemoteCommand;
use crate::usage::AccountUsageReply;

/// How long a request waits for the desktop's answer. It does not wait for the providers, only
/// right after the start for the detection of the installed CLIs.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn routes() -> Router<Arc<AppRouterState>> {
    Router::new()
        .route("/api/v1/usage", get(handle_usage))
        .route("/api/v1/usage/refresh", post(handle_refresh_usage))
}

async fn handle_usage(State(state): State<Arc<AppRouterState>>, headers: HeaderMap) -> Response {
    account_usage(&state, &headers, false).await
}

async fn handle_refresh_usage(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
) -> Response {
    account_usage(&state, &headers, true).await
}

async fn account_usage(state: &AppRouterState, headers: &HeaderMap, force: bool) -> Response {
    if authenticate(&state.bridge, headers).is_none() {
        return unauthorized_response();
    }
    let (reply, result) = AccountUsageReply::new();
    let command = RemoteCommand::ReadAccountUsage { force, reply };
    if state.bridge.send_command(command).is_ok() {
        tokio::select! {
            biased;
            () = state.wait_for_shutdown() => return shutting_down_response(),
            outcome = tokio::time::timeout(ANSWER_TIMEOUT, result.recv()) => {
                if let Ok(Ok(response)) = outcome {
                    return Json(response).into_response();
                }
            }
        }
    }
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "error": "CresoEdit did not answer." })),
    )
        .into_response()
}

#[cfg(test)]
mod tests;
