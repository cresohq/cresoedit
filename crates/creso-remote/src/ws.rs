//! WebSocket session loop and client command dispatch for `/api/v1/ws`.

use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::watch;
use tracing::debug;

use crate::auth::AuthenticatedDevice;
use crate::protocol::{ClientWsCommand, RemoteCommand, ServerEvent};
use crate::state::RemoteBridge;

/// WebSocket keepalive ping interval.
const WS_PING_INTERVAL: Duration = Duration::from_secs(25);

/// Close code sent when the session's device was revoked or logged out. The PWA shows the
/// pairing screen instead of reconnecting. Codes 4000–4999 are free for applications.
pub(crate) const CLOSE_CODE_REVOKED: u16 = 4401;

/// Counts the session in [`RemoteBridge::connected_clients`] for as long as it lives.
struct ClientGuard<'a>(&'a RemoteBridge);

impl<'a> ClientGuard<'a> {
    fn new(bridge: &'a RemoteBridge) -> Self {
        bridge.increment_clients();
        Self(bridge)
    }
}

impl Drop for ClientGuard<'_> {
    fn drop(&mut self) {
        self.0.decrement_clients();
    }
}

const fn revoked_close() -> Message {
    Message::Close(Some(CloseFrame {
        code: CLOSE_CODE_REVOKED,
        reason: Utf8Bytes::from_static("Device revoked"),
    }))
}

/// Longest wait for the client to answer the revoke close frame.
const CLOSE_HANDSHAKE_WAIT: Duration = Duration::from_millis(500);

/// Sends the revoke close frame and reads until the client answers it. Dropping a socket with
/// unread client data makes Windows reset the connection, and the client loses the close code.
async fn close_revoked<T, R>(ws_tx: &mut T, ws_rx: &mut R)
where
    T: SinkExt<Message> + Unpin,
    R: StreamExt<Item = Result<Message, axum::Error>> + Unpin,
{
    if ws_tx.send(revoked_close()).await.is_err() {
        return;
    }
    let answered = async {
        while let Some(Ok(message)) = ws_rx.next().await {
            if matches!(message, Message::Close(_)) {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(CLOSE_HANDSHAKE_WAIT, answered).await;
}

/// Runs an authenticated bidirectional WebSocket session until close, error, server shutdown,
/// or until the device is revoked.
pub(crate) async fn run_ws_session(
    socket: WebSocket,
    bridge: RemoteBridge,
    device: AuthenticatedDevice,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let _client = ClientGuard::new(&bridge);
    if *shutdown_rx.borrow() {
        return;
    }
    debug!(device_id = %device.id, device_label = %device.label, "Remote WebSocket connected");

    let (mut ws_tx, mut ws_rx) = socket.split();
    // Subscribed before the check below, so a revoke during the handshake cannot be missed.
    let mut revoked_rx = bridge.subscribe_revocations();
    if !bridge.is_device_paired(&device.id) {
        close_revoked(&mut ws_tx, &mut ws_rx).await;
        return;
    }
    let mut events_rx = bridge.subscribe_events();
    let mut ping_ticker = tokio::time::interval(WS_PING_INTERVAL);

    // Subscribed above, so nothing the client reloads after this event can be missed.
    if let Ok(text) = serde_json::to_string(&resync_event(&bridge))
        && ws_tx.send(Message::Text(text.into())).await.is_err()
    {
        return;
    }

    loop {
        tokio::select! {
            // Checked first, so server shutdown or device revocation preempts further work.
            biased;
            () = async {
                let _ = shutdown_rx.wait_for(|&stopped| stopped).await;
            } => {
                debug!(device_id = %device.id, "Closing Remote WebSocket on server shutdown");
                let _ = tokio::time::timeout(
                    Duration::from_millis(200),
                    ws_tx.send(Message::Close(None)),
                )
                .await;
                break;
            }
            changed = revoked_rx.changed() => {
                if changed.is_err() || !bridge.is_device_paired(&device.id) {
                    debug!(device_id = %device.id, "Closing Remote WebSocket of a revoked device");
                    close_revoked(&mut ws_tx, &mut ws_rx).await;
                    break;
                }
            }
            _ = ping_ticker.tick() => {
                if ws_tx.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
            event = events_rx.recv() => {
                match event {
                    Ok(ev) => {
                        if let Ok(text) = serde_json::to_string(&ev)
                            && ws_tx.send(Message::Text(text.into())).await.is_err()
                        {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        debug!(skipped, "WebSocket client lagged; sending workspace resync");
                        if let Ok(text) = serde_json::to_string(&resync_event(&bridge))
                            && ws_tx.send(Message::Text(text.into())).await.is_err()
                        {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = ws_rx.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if let Some(reply) = handle_ws_command(&bridge, text.as_str())
                            && let Ok(payload) = serde_json::to_string(&reply)
                            && ws_tx.send(Message::Text(payload.into())).await.is_err()
                        {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) => {
                        // Reading the close frame queued the reply; send it, or the client
                        // sees the connection drop without a closing handshake.
                        let _ = tokio::time::timeout(CLOSE_HANDSHAKE_WAIT, ws_tx.flush()).await;
                        break;
                    }
                    Some(Err(_)) | None => break,
                    Some(Ok(_)) => {}
                }
            }
        }
    }

    debug!(device_id = %device.id, "Remote WebSocket disconnected");
}

/// Tells the client to reload what it shows: sent on connect and after it lagged behind.
fn resync_event(bridge: &RemoteBridge) -> ServerEvent {
    ServerEvent::Resync {
        workspaces: bridge.list_workspaces(),
    }
}

/// Handles one client command and returns the event to send back to that client, if any.
///
/// Anything the socket does not know, including the commands that only exist as REST routes,
/// is answered with [`ServerEvent::CommandError`]; the session stays open.
fn handle_ws_command(bridge: &RemoteBridge, raw_text: &str) -> Option<ServerEvent> {
    let cmd: ClientWsCommand = match serde_json::from_str(raw_text) {
        Ok(c) => c,
        Err(err) => {
            return Some(ServerEvent::CommandError {
                message: format!("Invalid command payload: {err}"),
            });
        }
    };
    let Some(remote_cmd) = convert_ws_command(cmd) else {
        return Some(ServerEvent::Pong);
    };
    match bridge.send_command(remote_cmd) {
        Ok(()) => None,
        Err(message) => Some(ServerEvent::CommandError { message }),
    }
}

/// Maps a socket command to the command CresoEdit runs; `None` for [`ClientWsCommand::Ping`],
/// which the socket answers itself with [`ServerEvent::Pong`].
fn convert_ws_command(cmd: ClientWsCommand) -> Option<RemoteCommand> {
    match cmd {
        ClientWsCommand::Ping => None,
        ClientWsCommand::RefreshGit { workspace_id } => {
            Some(RemoteCommand::RefreshGit { workspace_id })
        }
        ClientWsCommand::PilotControl {
            workspace_id,
            action,
        } => Some(RemoteCommand::PilotControl {
            workspace_id,
            action,
        }),
    }
}

#[cfg(test)]
mod tests;
