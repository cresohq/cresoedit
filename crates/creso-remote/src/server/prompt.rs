//! REST handler that sends a prompt, optionally with images (`POST .../chats/{chat_id}/prompt`).

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{FromRequest, Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;
use tracing::warn;

use super::{
    AppRouterState, authenticate, dispatch_command, shutting_down_response, unauthorized_response,
};
use crate::protocol::{
    RemoteCommand, SendPromptError, SendPromptReply, SendPromptRequest, normalize_prompt_images,
};

/// How long the handler waits for the host to accept a prompt with images.
const HOST_REPLY_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) async fn handle_send_prompt(
    State(state): State<Arc<AppRouterState>>,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    request: Request,
) -> Response {
    // Authenticate before reading the body: this route allows large image uploads.
    if authenticate(&state.bridge, request.headers()).is_none() {
        return unauthorized_response();
    }
    let req = match Json::<SendPromptRequest>::from_request(request, &()).await {
        Ok(Json(req)) => req,
        Err(rejection) => return rejection.into_response(),
    };
    if let Err(err) = req.check_limits() {
        return error_response(&err);
    }
    if req.images.is_empty() {
        return dispatch_command(
            &state.bridge,
            RemoteCommand::SendPrompt {
                workspace_id,
                chat_id,
                prompt: req.prompt,
                images: Vec::new(),
                reply: None,
            },
        );
    }
    match state.bridge.active_chat_detail(&workspace_id, &chat_id) {
        Some(detail) if detail.summary.archived => {
            return error_response(&SendPromptError::Missing);
        }
        Some(detail) if detail.supports_images == Some(false) => {
            return error_response(&SendPromptError::ImagesUnsupported);
        }
        Some(_) => {}
        None => return error_response(&SendPromptError::Missing),
    }
    let uploads = req.images;
    let images = match tokio::task::spawn_blocking(move || normalize_prompt_images(&uploads)).await
    {
        Ok(Ok(images)) => images,
        Ok(Err(err)) => return error_response(&err),
        Err(err) => {
            warn!(%err, "Remote prompt image decoding stopped");
            return error_response(&SendPromptError::Failed(String::from(
                "CresoEdit could not read the images. Try again.",
            )));
        }
    };
    let (reply, result) = SendPromptReply::new();
    let command = RemoteCommand::SendPrompt {
        workspace_id,
        chat_id,
        prompt: req.prompt,
        images,
        reply: Some(reply),
    };
    if let Err(err) = state.bridge.send_command(command) {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": err })),
        )
            .into_response();
    }
    tokio::select! {
        biased;
        () = state.wait_for_shutdown() => shutting_down_response(),
        outcome = tokio::time::timeout(HOST_REPLY_TIMEOUT, result.recv()) => match outcome {
            Ok(Ok(Ok(()))) => (StatusCode::ACCEPTED, Json(json!({ "ok": true }))).into_response(),
            Ok(Ok(Err(err))) => error_response(&err),
            // The host dropped the request without answering: the chat or workspace is gone.
            Ok(Err(_)) => error_response(&SendPromptError::Missing),
            Err(_) => (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "error": "CresoEdit took too long to take the message. Try again." })),
            )
                .into_response(),
        }
    }
}

fn error_response(err: &SendPromptError) -> Response {
    let status = match err {
        SendPromptError::Missing => StatusCode::NOT_FOUND,
        SendPromptError::Failed(_) => StatusCode::CONFLICT,
        SendPromptError::ImagesTooLarge | SendPromptError::ImageTooLarge => {
            StatusCode::PAYLOAD_TOO_LARGE
        }
        SendPromptError::Empty
        | SendPromptError::TooManyImages
        | SendPromptError::InvalidImage(_)
        | SendPromptError::ImagesUnsupported => StatusCode::BAD_REQUEST,
    };
    (status, Json(json!({ "error": err.message() }))).into_response()
}
