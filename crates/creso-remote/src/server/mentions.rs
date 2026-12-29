//! `/` and `@` in the phone's message field: the commands of a chat, the files of a project, and
//! the check of what comes with a message.

#[cfg(test)]
mod tests;

use std::path::Path as FilePath;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use tracing::warn;

use super::{
    AppRouterState, SignedIn, forbidden_response, not_found_response, shutting_down_response,
};
use crate::protocol::{
    FileMatchesResponse, FileMention, FindFilesError, FindFilesReply, MAX_FILE_QUERY_BYTES,
    MentionError, PromptCommandsReply, PromptMentions, RemoteCommand,
};
use crate::state::RemoteBridge;

/// How long a request waits for the host.
const HOST_REPLY_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) fn routes() -> Router<Arc<AppRouterState>> {
    Router::new()
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/commands",
            get(handle_commands),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/files",
            get(handle_find_files),
        )
}

async fn handle_commands(
    State(state): State<Arc<AppRouterState>>,
    _: SignedIn,
    Path((workspace_id, chat_id)): Path<(String, String)>,
) -> Response {
    let (reply, answer) = PromptCommandsReply::new();
    let command = RemoteCommand::ListPromptCommands {
        workspace_id,
        chat_id,
        reply,
    };
    match ask_host(&state, command, answer.recv()).await {
        Ok(Some(commands)) => Json(commands).into_response(),
        Ok(None) => not_found_response("Chat not found"),
        Err(response) => *response,
    }
}

#[derive(Debug, serde::Deserialize)]
struct FileQuery {
    /// What the user typed after `@`.
    #[serde(default)]
    q: String,
}

async fn handle_find_files(
    State(state): State<Arc<AppRouterState>>,
    _: SignedIn,
    Path(workspace_id): Path<String>,
    Query(FileQuery { q: query }): Query<FileQuery>,
) -> Response {
    if !state.bridge.file_mentions_enabled() {
        return forbidden_response(FindFilesError::Off.message());
    }
    if query.len() > MAX_FILE_QUERY_BYTES {
        return Json(FileMatchesResponse { files: Vec::new() }).into_response();
    }
    let (reply, answer) = FindFilesReply::new();
    let command = RemoteCommand::FindFiles {
        workspace_id,
        query,
        reply,
    };
    match ask_host(&state, command, answer.recv()).await {
        Ok(Some(Ok(files))) => Json(FileMatchesResponse { files }).into_response(),
        Ok(Some(Err(FindFilesError::Off))) => forbidden_response(FindFilesError::Off.message()),
        Ok(unavailable) => {
            let error = unavailable.and_then(Result::err);
            let error = error.unwrap_or(FindFilesError::NotOpen).message();
            (StatusCode::CONFLICT, Json(json!({ "error": error }))).into_response()
        }
        Err(response) => *response,
    }
}

/// Sends `command` to the host and waits for its answer. `None`: the host gave none.
async fn ask_host<T, E>(
    state: &AppRouterState,
    command: RemoteCommand,
    answer: impl Future<Output = Result<T, E>>,
) -> Result<Option<T>, Box<Response>> {
    let unavailable = |error: &str| {
        let error = Json(json!({ "error": error }));
        Box::new((StatusCode::SERVICE_UNAVAILABLE, error).into_response())
    };
    if let Err(err) = state.bridge.send_command(command) {
        return Err(unavailable(&err));
    }
    tokio::select! {
        biased;
        () = state.wait_for_shutdown() => Err(Box::new(shutting_down_response())),
        answer = tokio::time::timeout(HOST_REPLY_TIMEOUT, answer) => answer
            .map(Result::ok)
            .map_err(|_| unavailable("CresoEdit took too long to answer. Try again.")),
    }
}

/// Checks what the user picked for a message, before the host gets it. The host looks up the
/// skills itself.
pub(super) async fn check(
    bridge: &RemoteBridge,
    workspace_id: &str,
    mentions: &PromptMentions,
) -> Result<(), MentionError> {
    mentions.check_limits()?;
    if mentions.files.is_empty() {
        return Ok(());
    }
    if !bridge.file_mentions_enabled() {
        return Err(MentionError::FilesOff);
    }
    let files = mentions.files.clone();
    let Some(root) = bridge.project_root(workspace_id) else {
        let gone = files.into_iter().next().map_or_default(|file| file.path);
        return Err(MentionError::File(gone));
    };
    let look = tokio::task::spawn_blocking(move || {
        files.iter().try_for_each(|file| check_file(&root, file))
    });
    match tokio::time::timeout(HOST_REPLY_TIMEOUT, look).await {
        Ok(Ok(checked)) => checked,
        Ok(Err(err)) => {
            warn!(%err, "Looking up the files of a prompt stopped");
            Err(MentionError::Unreachable(String::from("try again.")))
        }
        Err(_) => Err(MentionError::Unreachable(String::from(
            "the computer of this project does not answer.",
        ))),
    }
}

/// Whether the file exists in the project once every link is followed.
fn check_file(root: &FilePath, file: &FileMention) -> Result<(), MentionError> {
    let not_there = || MentionError::File(file.path.clone());
    let path = file.path_in(root).ok_or_else(not_there)?;
    let unreachable = |err: std::io::Error| MentionError::Unreachable(err.to_string());
    let inside = if creso_ssh::is_remote(root) {
        creso_ssh::ops::is_inside(root, &path).map_err(unreachable)?
    } else {
        let root = root.canonicalize().map_err(unreachable)?;
        match path.canonicalize() {
            Ok(path) => path.starts_with(root),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
            Err(err) => return Err(unreachable(err)),
        }
    };
    inside.then_some(()).ok_or_else(not_there)
}
