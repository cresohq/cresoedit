//! Dictation of the phone app. The phone sends a whole recording and gets its text; nothing of it
//! is kept here, so asking again after a lost answer does no harm.

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::json;

use super::{AppRouterState, SignedIn, shutting_down_response};
use crate::protocol::{
    DICTATION_BODY_LIMIT, DICTATION_BYTES_PER_SECOND, Dictation, DictationError, DictationReply,
    DictationResponse, RemoteCommand,
};
use crate::relay::Pcm;

/// A large model on a slow computer takes minutes.
const ANSWER_TIMEOUT: Duration = Duration::from_mins(10);

/// How long the text may take. It is twice the length of a long recording, and the app waits a
/// little longer.
fn answer_timeout(what: &Dictation) -> Duration {
    let seconds = match what {
        Dictation::Prepare => 0,
        Dictation::WriteDown(sound) => sound.0.len() / DICTATION_BYTES_PER_SECOND,
    };
    let twice = Duration::from_secs(u64::try_from(seconds).unwrap_or(u64::MAX).saturating_mul(2));
    ANSWER_TIMEOUT.max(twice)
}

pub(super) fn routes() -> Router<Arc<AppRouterState>> {
    Router::new()
        .route(
            "/api/v1/dictation",
            post(handle_dictation).layer(DefaultBodyLimit::max(DICTATION_BODY_LIMIT)),
        )
        .route("/api/v1/dictation/prepare", post(handle_prepare))
}

/// The user starts to speak.
async fn handle_prepare(State(state): State<Arc<AppRouterState>>, _: SignedIn) -> Response {
    match ask(&state, Dictation::Prepare).await {
        Ok(_) => Json(json!({ "ok": true })).into_response(),
        Err(response) => *response,
    }
}

/// Writes down the sound in `body`.
async fn handle_dictation(
    State(state): State<Arc<AppRouterState>>,
    _: SignedIn,
    body: Bytes,
) -> Response {
    if body.is_empty() || !body.len().is_multiple_of(2) {
        let error = json!({ "error": "This is no recording." });
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }
    match ask(&state, Dictation::WriteDown(Pcm(body.into()))).await {
        Ok(text) => Json(DictationResponse { text }).into_response(),
        Err(response) => *response,
    }
}

async fn ask(state: &AppRouterState, what: Dictation) -> Result<String, Box<Response>> {
    let timeout = answer_timeout(&what);
    let (reply, answer) = DictationReply::new();
    let command = RemoteCommand::Dictate { what, reply };
    if let Err(error) = state.bridge.send_command(command) {
        return Err(Box::new(refused(&DictationError::Failed(error))));
    }
    tokio::select! {
        biased;
        () = state.wait_for_shutdown() => Err(Box::new(shutting_down_response())),
        answer = tokio::time::timeout(timeout, answer.recv()) => match answer {
            Ok(Ok(answer)) => answer.map_err(|error| Box::new(refused(&error))),
            // The editor closed meanwhile.
            Ok(Err(_)) => Err(Box::new(refused(&DictationError::NotOpen))),
            Err(_) => Err(Box::new(refused(&DictationError::Failed(
                "it took too long".to_owned(),
            )))),
        },
    }
}

fn refused(error: &DictationError) -> Response {
    let status = match error {
        DictationError::Failed(_) => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::CONFLICT,
    };
    let body = json!({ "error": error.message(), "code": error.code() });
    (status, Json(body)).into_response()
}
