//! `GET /api/v1/live`: the WebSocket of a Live call. The desktop runs the call; this only moves
//! frames between it and the phone, and ends with the device's pairing. Next to it the list of
//! saved conversations.

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Json, Router};
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio::time::Instant;
use tracing::{debug, warn};

use super::{
    AppRouterState, authenticate, forbidden_response, origin_allowed, unauthorized_response,
};
use crate::auth::AuthenticatedDevice;
use crate::live_call::{
    LiveCaller, LiveClientMessage, LiveFrame, LiveProblem, LiveServerMessage, LiveStart,
};
use crate::protocol::RemoteCommand;
use crate::ws::{ClientGuard, close_revoked};

/// How long the phone may take to say what it wants.
const START_TIMEOUT: Duration = Duration::from_secs(10);
const PING_INTERVAL: Duration = Duration::from_secs(10);
/// A phone that answers no ping for this long is gone, even if the connection looks open.
const SILENCE_LIMIT: Duration = Duration::from_secs(35);
/// How long sending one message may take. A dead connection otherwise blocks for minutes.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// Largest message taken from the phone; spoken sentences are far shorter.
const MAX_MESSAGE_BYTES: usize = 64 * 1024;

pub(super) fn routes() -> Router<Arc<AppRouterState>> {
    Router::new()
        .route("/api/v1/live", get(handle_live))
        .route("/api/v1/live/conversations", get(handle_conversations))
        .route(
            "/api/v1/live/conversations/{conversation_id}",
            delete(handle_delete_conversation),
        )
}

async fn handle_conversations(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let store = state.bridge.live_conversations().clone();
    match tokio::task::spawn_blocking(move || store.list()).await {
        Ok(list) => Json(list).into_response(),
        Err(err) => {
            warn!(%err, "Could not list the Live conversations");
            let error = json!({ "error": "The conversations could not be read." });
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

async fn handle_delete_conversation(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let store = state.bridge.live_conversations().clone();
    match tokio::task::spawn_blocking(move || store.delete(&id)).await {
        Ok(Ok(())) => Json(json!({ "status": "deleted" })).into_response(),
        failed => {
            warn!(?failed, "Could not delete a Live conversation");
            let error = json!({ "error": "The conversation could not be deleted." });
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

async fn handle_live(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !origin_allowed(&headers, state.public_origin.as_deref()) {
        warn!("Rejected a Live call from a foreign Origin");
        return forbidden_response("Origin not allowed");
    }
    let Some(device) = authenticate(&state.bridge, &headers) else {
        return unauthorized_response();
    };
    ws.max_message_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| run(socket, state, device))
}

async fn run(mut socket: WebSocket, state: Arc<AppRouterState>, device: AuthenticatedDevice) {
    // Counts as a connected phone, so the chats a call asks about are kept up to date.
    let _client = ClientGuard::new(&state.bridge);
    let start = tokio::time::timeout(START_TIMEOUT, first_message(&mut socket)).await;
    let Ok(Some(start)) = start else {
        return;
    };
    let (incoming_tx, incoming) = async_channel::unbounded();
    let (outgoing, outgoing_rx) = async_channel::unbounded();
    debug!(device_id = %device.id, resumes = start.call_id.is_some(), "Live call connected");
    let refused = outgoing.clone();
    let opened = state
        .bridge
        .send_command(RemoteCommand::OpenLiveCall(LiveCaller {
            device_id: device.id.clone(),
            start,
            incoming,
            outgoing,
        }));
    if let Err(message) = opened {
        let problem = LiveProblem::Agent;
        for message in [
            LiveServerMessage::Failed { problem, message },
            LiveServerMessage::Ended,
        ] {
            let _ = refused.try_send(LiveFrame::Message(message));
        }
    }
    drop(refused);
    serve(socket, &state, &device, &incoming_tx, &outgoing_rx).await;
    debug!(device_id = %device.id, "Live call disconnected");
}

async fn first_message(socket: &mut WebSocket) -> Option<LiveStart> {
    while let Some(Ok(message)) = socket.next().await {
        if let Message::Text(text) = message {
            return match serde_json::from_str(text.as_str()) {
                Ok(LiveClientMessage::Start(start)) => Some(start),
                _ => None,
            };
        }
    }
    None
}

async fn serve(
    socket: WebSocket,
    state: &AppRouterState,
    device: &AuthenticatedDevice,
    incoming: &Sender<LiveClientMessage>,
    outgoing: &Receiver<LiveFrame>,
) {
    let (mut tx, mut rx) = socket.split();
    let mut revoked = state.bridge.subscribe_revocations();
    revoked.mark_changed();
    let mut ping = tokio::time::interval(PING_INTERVAL);
    let mut heard = Instant::now();
    loop {
        tokio::select! {
            biased;
            () = state.wait_for_shutdown() => break,
            changed = revoked.changed() => {
                if changed.is_err() || !state.bridge.is_device_paired(&device.id) {
                    close_revoked(&mut tx, &mut rx).await;
                    return;
                }
            }
            message = rx.next() => {
                heard = Instant::now();
                match message {
                    Some(Ok(Message::Text(text))) => {
                        // Something a newer app says is no reason to end the call.
                        if let Ok(message) = serde_json::from_str(text.as_str())
                            && incoming.try_send(message).is_err()
                        {
                            break;
                        }
                    }
                    Some(Ok(Message::Binary(pcm))) => {
                        if incoming.try_send(LiveClientMessage::Sound(pcm.into())).is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => {}
                }
            }
            _ = ping.tick() => {
                if heard.elapsed() > SILENCE_LIMIT
                    || !send(&mut tx, Message::Ping(Vec::new().into())).await
                {
                    return;
                }
            }
            frame = outgoing.recv() => {
                let message = match frame {
                    Ok(LiveFrame::Message(message)) => match serde_json::to_string(&message) {
                        Ok(text) => Message::Text(text.into()),
                        Err(err) => {
                            warn!(%err, "Could not send a Live message");
                            continue;
                        }
                    },
                    Ok(LiveFrame::Sound { turn, pcm }) => {
                        Message::Binary(LiveFrame::sound_bytes(turn, &pcm).into())
                    }
                    Err(_) => break,
                };
                if !send(&mut tx, message).await {
                    return;
                }
            }
        }
    }
    let _ = tokio::time::timeout(Duration::from_millis(500), tx.close()).await;
}

/// Sends one message. Returns `false` when the phone is gone.
pub(super) async fn send(tx: &mut SplitSink<WebSocket, Message>, message: Message) -> bool {
    matches!(
        tokio::time::timeout(SEND_TIMEOUT, tx.send(message)).await,
        Ok(Ok(()))
    )
}
