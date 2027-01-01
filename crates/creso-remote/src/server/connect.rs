//! Automatic connections: tickets for other devices, and what the chat manager does with them.

use std::sync::Arc;
use std::time::Duration;

use async_channel::Receiver;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use creso_core::clock::unix_secs;
use serde_json::json;

use super::{
    AppRouterState, SignedJson, authenticate, shutting_down_response, unauthorized_response,
};
use crate::Reply;
use crate::auth::ConnectError;
use crate::protocol::{
    ConnectCall, IntroductionDto, JoinRequest, OfferResponse, RemoteCommand, TicketRequest,
};

/// The other computer may be off, and the phone waits for the answer.
const ANSWERS_WITHIN: Duration = Duration::from_secs(12);
/// More addresses than a computer has.
const MOST_ADDRESSES: usize = 4;

pub(super) fn routes() -> Router<Arc<AppRouterState>> {
    Router::new()
        .route("/api/v1/connect/tickets", post(handle_ticket))
        .route("/api/v1/connect/offers", post(handle_offer))
        .route("/api/v1/connect/join", post(handle_join))
}

fn refusal(error: ConnectError) -> Response {
    let status = match error {
        ConnectError::Off | ConnectError::NotAllowed | ConnectError::Removed => {
            StatusCode::FORBIDDEN
        }
        ConnectError::Refused => StatusCode::CONFLICT,
        ConnectError::NotReachable => StatusCode::SERVICE_UNAVAILABLE,
        ConnectError::Unknown => StatusCode::NOT_FOUND,
        ConnectError::NotSaved => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let body = json!({ "error": error.to_string(), "code": error.code() });
    (status, Json(body)).into_response()
}

async fn handle_ticket(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    SignedJson(request): SignedJson<TicketRequest>,
) -> Response {
    let Some(device) = authenticate(&state.bridge, &headers) else {
        return unauthorized_response();
    };
    let scanned_ago = request.scanned_ago_secs;
    match (state.bridge).introduce(&device.id, &request.client_id, scanned_ago) {
        Ok(ticket) => Json(ticket).into_response(),
        Err(error) => refusal(error),
    }
}

async fn handle_offer(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    SignedJson(mut offer): SignedJson<IntroductionDto>,
) -> Response {
    let Some(device) = authenticate(&state.bridge, &headers) else {
        return unauthorized_response();
    };
    let phone = match state.bridge.introducing_phone(&device.id) {
        Ok(phone) => phone,
        Err(error) => return refusal(error),
    };
    offer.addresses.truncate(MOST_ADDRESSES);
    // Older phones do not say when it was.
    let scanned_at_secs = offer
        .scanned_ago_secs
        .map_or(phone.paired_at_secs, |ago| unix_secs().saturating_sub(ago));
    let (reply, answer) = Reply::new();
    let call = ConnectCall::Offer {
        offer,
        scanned_at_secs,
        reply,
    };
    let answer = ask(&state, call, answer).await;
    match answer {
        Ok(Ok(connected)) => Json(OfferResponse { connected }).into_response(),
        // It goes on without the phone.
        Ok(Err(ConnectError::NotReachable)) => {
            Json(OfferResponse { connected: false }).into_response()
        }
        Ok(Err(error)) => refusal(error),
        Err(Closing) => shutting_down_response(),
    }
}

async fn handle_join(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    SignedJson(request): SignedJson<JoinRequest>,
) -> Response {
    let Some(device) = authenticate(&state.bridge, &headers) else {
        return unauthorized_response();
    };
    let phone = match state.bridge.introducing_phone(&device.id) {
        Ok(phone) => phone,
        Err(error) => return refusal(error),
    };
    let (reply, answer) = Reply::new();
    let call = ConnectCall::Join {
        client_id: phone.client.id,
        paired_at_secs: phone.paired_at_secs,
        host_id: request.host_id,
        reply,
    };
    match ask(&state, call, answer).await {
        Ok(Ok(introduction)) => Json(introduction).into_response(),
        Ok(Err(error)) => refusal(error),
        Err(Closing) => shutting_down_response(),
    }
}

/// The server ends before there is an answer.
struct Closing;

/// Waits for the chat manager. One that takes too long still waits for the other computer.
async fn ask<T>(
    state: &AppRouterState,
    call: ConnectCall,
    answer: Receiver<Result<T, ConnectError>>,
) -> Result<Result<T, ConnectError>, Closing> {
    let sent = state.bridge.send_command(RemoteCommand::Connect(call));
    if sent.is_err() {
        return Err(Closing);
    }
    tokio::select! {
        answer = answer.recv() => answer.map_err(|_| Closing),
        () = tokio::time::sleep(ANSWERS_WITHIN) => Ok(Err(ConnectError::NotReachable)),
        () = state.wait_for_shutdown() => Err(Closing),
    }
}

#[cfg(test)]
mod tests;
