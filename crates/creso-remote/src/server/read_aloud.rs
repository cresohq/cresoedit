//! Reads one chat reply aloud on the phone, see [`crate::read_aloud`]. The desktop makes the
//! sound; this finds the text and moves the frames.

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use async_channel::Receiver;
use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use creso_agents::ChatMessageRole;
use futures_util::StreamExt;
use tracing::warn;

use super::live_call::send;
use super::{
    AppRouterState, authenticate, forbidden_response, origin_allowed, unauthorized_response,
};
use crate::protocol::RemoteCommand;
use crate::read_aloud::{ReadAloudCaller, ReadAloudEnded, ReadAloudFrame};
use crate::state::RemoteBridge;
use crate::ws::close_revoked;

/// The phone only ever closes this connection.
const MAX_MESSAGE_BYTES: usize = 1024;
/// Finds a phone that is gone although the connection looks open.
const PING_INTERVAL: Duration = Duration::from_secs(5);

pub(super) fn routes() -> Router<Arc<AppRouterState>> {
    Router::new().route(
        "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/messages/{message_id}/read-aloud",
        get(handle_read_aloud),
    )
}

async fn handle_read_aloud(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id, message_id)): Path<(String, String, u64)>,
    ws: WebSocketUpgrade,
) -> Response {
    if !origin_allowed(&headers, state.public_origin.as_deref()) {
        warn!("Rejected reading aloud for a foreign Origin");
        return forbidden_response("Origin not allowed");
    }
    let Some(device) = authenticate(&state.bridge, &headers) else {
        return unauthorized_response();
    };
    ws.max_message_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| async move {
            let (outgoing, frames) = async_channel::unbounded();
            let refused = outgoing.clone();
            if let Err(message) =
                start(&state.bridge, &workspace_id, &chat_id, message_id, outgoing).await
            {
                let _ = refused.try_send(ReadAloudFrame::Ended(ReadAloudEnded::failed(message)));
            }
            drop(refused);
            serve(socket, &state, &device.id, &frames).await;
        })
}

/// Hands the text to the desktop, or says why it cannot be read.
async fn start(
    bridge: &RemoteBridge,
    workspace_id: &str,
    chat_id: &str,
    message_id: u64,
    outgoing: async_channel::Sender<ReadAloudFrame>,
) -> Result<(), String> {
    // The phone may not have heard of the change yet.
    if !bridge.read_aloud_enabled() {
        return Err(String::from(
            "Turn on Read replies aloud in Settings → Speech on the computer.",
        ));
    }
    let text = reply_text(bridge, workspace_id, chat_id, message_id)
        .await
        .ok_or("This message is not there any more.")?;
    bridge.send_command(RemoteCommand::ReadAloud(ReadAloudCaller { text, outgoing }))
}

/// The text of an agent's reply in an active or archived chat.
async fn reply_text(
    bridge: &RemoteBridge,
    workspace_id: &str,
    chat_id: &str,
    message_id: u64,
) -> Option<String> {
    let messages = if let Some(detail) = bridge.active_chat_detail(workspace_id, chat_id) {
        detail.messages
    } else {
        let (cwd, chat) = bridge.archived_chat(workspace_id, chat_id)?;
        let load = move || chat.transcript.load_for_workspace(&cwd);
        match tokio::task::spawn_blocking(load).await {
            Ok(Ok(stored)) => stored.messages,
            error => {
                warn!(%chat_id, ?error, "Could not read an archived chat aloud");
                return None;
            }
        }
    };
    messages
        .iter()
        .find(|message| message.id == message_id && message.role == ChatMessageRole::Assistant)
        .map(|message| message.text.clone())
}

/// Dropping `frames` at the end tells the desktop to stop.
async fn serve(
    socket: WebSocket,
    state: &AppRouterState,
    device_id: &str,
    frames: &Receiver<ReadAloudFrame>,
) {
    let (mut tx, mut rx) = socket.split();
    let mut revoked = state.bridge.subscribe_revocations();
    revoked.mark_changed();
    let mut ping = tokio::time::interval(PING_INTERVAL);
    loop {
        let message = tokio::select! {
            biased;
            () = state.wait_for_shutdown() => break,
            changed = revoked.changed() => {
                if changed.is_err() || !state.bridge.is_device_paired(device_id) {
                    return close_revoked(&mut tx, &mut rx).await;
                }
                continue;
            }
            message = rx.next() => match message {
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => continue,
            },
            _ = ping.tick() => Message::Ping(Vec::new().into()),
            frame = frames.recv() => match frame {
                Ok(ReadAloudFrame::Sound(pcm)) => Message::Binary(pcm.into()),
                Ok(ReadAloudFrame::Ended(end)) => match serde_json::to_string(&end) {
                    Ok(text) => {
                        send(&mut tx, Message::Text(text.into())).await;
                        break;
                    }
                    Err(_) => break,
                },
                Err(_) => break,
            },
        };
        if !send(&mut tx, message).await {
            return;
        }
    }
    let _ = tokio::time::timeout(
        Duration::from_millis(500),
        futures_util::SinkExt::close(&mut tx),
    )
    .await;
}
