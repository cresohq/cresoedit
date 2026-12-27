//! `/api/v1/workspaces/{id}/routines`: the workspace's routines, the values of the form for one,
//! and creating, changing, running, and deleting them.
//!
//! The list answers 404 when Routines is off on the desktop or the workspace has not sent any.
//! Everything else is decided by the desktop, except that work can only be started while
//! **Allow remote approvals** is on: a routine's agent works in Full Auto.

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;

use super::{
    AppRouterState, approvals_denied, authenticate, not_found_response, shutting_down_response,
    unauthorized_response,
};
use crate::protocol::RemoteCommand;
use crate::routines::{
    CreateRoutineRequest, EditRoutineRequest, RoutineAction, RoutineAnswer, RoutineError,
    RoutineReply, RoutinesResponse, RunRoutineRequest,
};

/// How long the handler waits for the desktop. A phone repeats a request without an answer.
const HOST_REPLY_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest request ID taken.
const MAX_REQUEST_ID_LEN: usize = 128;

pub(super) fn routes() -> Router<Arc<AppRouterState>> {
    let one = "/api/v1/workspaces/{workspace_id}/routines/{routine_id}";
    Router::new()
        .route(
            "/api/v1/workspaces/{workspace_id}/routines",
            get(handle_routines).post(handle_create),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/routines/new",
            get(handle_new_form),
        )
        .route(
            one,
            get(handle_edit_form).put(handle_edit).delete(handle_delete),
        )
        .route(&format!("{one}/run"), post(handle_run))
        .route(&format!("{one}/stop"), post(handle_stop))
        .route(&format!("{one}/pause"), post(handle_pause))
        .route(&format!("{one}/resume"), post(handle_resume))
}

type Bridge = State<Arc<AppRouterState>>;
type RoutinePath = Path<(String, String)>;

async fn handle_routines(
    State(state): Bridge,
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

async fn handle_new_form(
    State(state): Bridge,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
) -> Response {
    ask_desktop(&state, &headers, workspace_id, RoutineAction::NewForm).await
}

async fn handle_edit_form(
    State(state): Bridge,
    headers: HeaderMap,
    Path((workspace_id, id)): RoutinePath,
) -> Response {
    let action = RoutineAction::EditForm { id };
    ask_desktop(&state, &headers, workspace_id, action).await
}

async fn handle_create(
    State(state): Bridge,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(request): Json<CreateRoutineRequest>,
) -> Response {
    let action = RoutineAction::Create(Box::new(request));
    ask_desktop(&state, &headers, workspace_id, action).await
}

async fn handle_edit(
    State(state): Bridge,
    headers: HeaderMap,
    Path((workspace_id, id)): RoutinePath,
    Json(request): Json<EditRoutineRequest>,
) -> Response {
    let request = Box::new(request);
    let action = RoutineAction::Edit { id, request };
    ask_desktop(&state, &headers, workspace_id, action).await
}

async fn handle_delete(
    State(state): Bridge,
    headers: HeaderMap,
    Path((workspace_id, id)): RoutinePath,
) -> Response {
    let action = RoutineAction::Delete { id };
    ask_desktop(&state, &headers, workspace_id, action).await
}

async fn handle_run(
    State(state): Bridge,
    headers: HeaderMap,
    Path((workspace_id, id)): RoutinePath,
    Json(RunRoutineRequest { request_id }): Json<RunRoutineRequest>,
) -> Response {
    let action = RoutineAction::Run { id, request_id };
    ask_desktop(&state, &headers, workspace_id, action).await
}

async fn handle_stop(
    State(state): Bridge,
    headers: HeaderMap,
    Path((workspace_id, id)): RoutinePath,
) -> Response {
    let action = RoutineAction::Stop { id };
    ask_desktop(&state, &headers, workspace_id, action).await
}

async fn handle_pause(
    State(state): Bridge,
    headers: HeaderMap,
    Path((workspace_id, id)): RoutinePath,
) -> Response {
    let action = RoutineAction::Pause { id };
    ask_desktop(&state, &headers, workspace_id, action).await
}

async fn handle_resume(
    State(state): Bridge,
    headers: HeaderMap,
    Path((workspace_id, id)): RoutinePath,
) -> Response {
    let action = RoutineAction::Resume { id };
    ask_desktop(&state, &headers, workspace_id, action).await
}

/// Checks the device and the approvals setting, hands `action` to the desktop, and waits for the
/// answer.
async fn ask_desktop(
    state: &AppRouterState,
    headers: &HeaderMap,
    workspace_id: String,
    action: RoutineAction,
) -> Response {
    if authenticate(&state.bridge, headers).is_none() {
        return unauthorized_response();
    }
    if action.starts_work()
        && let Some(denied) = approvals_denied(&state.bridge)
    {
        return denied;
    }
    if !has_usable_request_id(&action) {
        let problem = String::from("The request has no usable request_id.");
        return error_response(&RoutineError::Invalid(problem));
    }
    let (reply, result) = RoutineReply::new();
    let command = RemoteCommand::Routine {
        workspace_id,
        action,
        reply,
    };
    if let Err(err) = state.bridge.send_command(command) {
        return unanswered_response(&err);
    }
    tokio::select! {
        biased;
        () = state.wait_for_shutdown() => shutting_down_response(),
        outcome = tokio::time::timeout(HOST_REPLY_TIMEOUT, result.recv()) => match outcome {
            Ok(Ok(Ok(answer))) => answer_response(answer),
            Ok(Ok(Err(err))) => error_response(&err),
            // The desktop dropped the request without answering: the workspace is gone.
            Ok(Err(_)) => error_response(&RoutineError::Off),
            Err(_) => unanswered_response("CresoEdit took too long to answer. Try again."),
        }
    }
}

/// Creating and running are only safe to repeat with an ID.
fn has_usable_request_id(action: &RoutineAction) -> bool {
    let id = match action {
        RoutineAction::Create(request) => &request.request_id,
        RoutineAction::Run { request_id, .. } => request_id,
        _ => return true,
    };
    !id.trim().is_empty() && id.len() <= MAX_REQUEST_ID_LEN
}

fn answer_response(answer: RoutineAnswer) -> Response {
    match answer {
        RoutineAnswer::Form(form) => Json(form).into_response(),
        RoutineAnswer::Saved { id } => Json(json!({ "ok": true, "id": id })).into_response(),
        RoutineAnswer::Done => Json(json!({ "ok": true })).into_response(),
    }
}

fn error_response(err: &RoutineError) -> Response {
    let status = match err {
        RoutineError::Gone => StatusCode::NOT_FOUND,
        RoutineError::Invalid(_) => StatusCode::BAD_REQUEST,
        RoutineError::NotSaved => StatusCode::INTERNAL_SERVER_ERROR,
        RoutineError::Off
        | RoutineError::Loading
        | RoutineError::Unreadable
        | RoutineError::Changed
        | RoutineError::NeedsConfirmation
        | RoutineError::Running => StatusCode::CONFLICT,
    };
    let body = json!({ "error": err.message(), "code": err.code() });
    (status, Json(body)).into_response()
}

fn unanswered_response(message: &str) -> Response {
    let body = json!({ "error": message });
    (StatusCode::SERVICE_UNAVAILABLE, Json(body)).into_response()
}
