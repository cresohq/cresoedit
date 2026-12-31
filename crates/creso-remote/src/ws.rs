//! WebSocket session loop and client command dispatch for `/api/v1/ws`.

use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::watch;
use tokio::time::Interval;
use tracing::{debug, warn};

use crate::auth::AuthenticatedDevice;
use crate::live::LiveChat;
use crate::protocol::{ClientWsCommand, RemoteCommand, ServerEvent};
use crate::state::RemoteBridge;

/// WebSocket keepalive ping interval.
const WS_PING_INTERVAL: Duration = Duration::from_secs(25);

/// Close code sent when the session's device was revoked or logged out. The phone app shows the
/// pairing screen instead of reconnecting. Codes 4000–4999 are free for applications.
pub const CLOSE_CODE_REVOKED: u16 = 4401;

/// Counts the session in [`RemoteBridge::connected_clients`] for as long as it lives.
pub(crate) struct ClientGuard<'a>(&'a RemoteBridge);

impl<'a> ClientGuard<'a> {
    pub(crate) fn new(bridge: &'a RemoteBridge) -> Self {
        bridge.increment_clients();
        Self(bridge)
    }
}

impl Drop for ClientGuard<'_> {
    fn drop(&mut self) {
        self.0.decrement_clients();
    }
}

/// Counts another computer that is connected for as long as it lives.
pub(crate) struct ComputerGuard<'a>(&'a RemoteBridge);

impl<'a> ComputerGuard<'a> {
    pub(crate) fn new(bridge: &'a RemoteBridge) -> Self {
        bridge.count_computer(true);
        Self(bridge)
    }
}

impl Drop for ComputerGuard<'_> {
    fn drop(&mut self) {
        self.0.count_computer(false);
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
pub(crate) async fn close_revoked<T, R>(ws_tx: &mut T, ws_rx: &mut R)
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

/// Sends one event; `false` when the connection is gone.
async fn send_event<T>(ws_tx: &mut T, event: &ServerEvent) -> bool
where
    T: SinkExt<Message> + Unpin,
{
    match serde_json::to_string(event) {
        Ok(text) => ws_tx.send(Message::Text(text.into())).await.is_ok(),
        Err(err) => {
            warn!(%err, "Could not send an event to a paired device");
            true
        }
    }
}

async fn close_for_shutdown<T: SinkExt<Message> + Unpin>(ws_tx: &mut T) {
    let close = ws_tx.send(Message::Close(None));
    let _ = tokio::time::timeout(Duration::from_millis(200), close).await;
}

/// Resolves when the client has to answer: regularly, and when there is a notification for it. It
/// goes out as a push when the phone looks connected but is gone.
async fn ping_due(ticker: &mut Interval, asked: &mut watch::Receiver<u64>) {
    tokio::select! {
        _ = ticker.tick() => {}
        _ = asked.changed() => {}
    }
}

/// Runs an authenticated bidirectional WebSocket session until close, error, server shutdown,
/// or until the device is revoked. `chat_deltas`: the client follows its open chat itself
/// ([`ClientWsCommand::WatchChat`]) and does not want every chat in full.
pub(crate) async fn run_ws_session(
    socket: WebSocket,
    bridge: RemoteBridge,
    device: AuthenticatedDevice,
    chat_deltas: bool,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let _client = ClientGuard::new(&bridge);
    let phone = bridge.present_phone(&device.id);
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
    let mut chats_rx = bridge.subscribe_chat_changes();
    let mut asked_rx = bridge.subscribe_asked_for_signs();
    let mut live: Option<LiveChat> = None;
    let mut ping_ticker = tokio::time::interval(WS_PING_INTERVAL);

    // Subscribed above, so nothing the client reloads after this event can be missed.
    if !send_event(&mut ws_tx, &resync_event(&bridge)).await {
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
                close_for_shutdown(&mut ws_tx).await;
                break;
            }
            changed = revoked_rx.changed() => {
                if changed.is_err() || !bridge.is_device_paired(&device.id) {
                    debug!(device_id = %device.id, "Closing Remote WebSocket of a revoked device");
                    close_revoked(&mut ws_tx, &mut ws_rx).await;
                    break;
                }
            }
            () = ping_due(&mut ping_ticker, &mut asked_rx) => {
                if ws_tx.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
            event = events_rx.recv() => {
                match event {
                    Ok(ev) => {
                        if let Some(ev) = event_for_client(ev, chat_deltas)
                            && !send_event(&mut ws_tx, &ev).await
                        {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        debug!(skipped, "WebSocket client lagged; sending workspace resync");
                        if !send_event(&mut ws_tx, &resync_event(&bridge)).await {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = ws_rx.next() => {
                if matches!(incoming, Some(Ok(_))) {
                    phone.heard();
                }
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let reply = handle_ws_command(&bridge, &mut live, text.as_str());
                        // The chat may have changed since the client loaded it.
                        if live.as_ref().is_some_and(LiveChat::is_new) {
                            chats_rx.mark_changed();
                        }
                        if let Some(reply) = reply
                            && !send_event(&mut ws_tx, &reply).await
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
            // Last and only while the client keeps up: a change it has no room for stays marked
            // and goes out with the next update.
            changed = chats_rx.changed(), if live.as_ref().is_some_and(LiveChat::can_send) => {
                if changed.is_err() {
                    break;
                }
                if let Some(update) = live.as_mut().and_then(|live| live.next_update(&bridge))
                    && !send_event(&mut ws_tx, &update).await
                {
                    break;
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
        chat_deltas: true,
    }
}

/// Leaves out of a broadcast event what a `chat_deltas` client does not need: chats it follows
/// itself, and lists that did not change.
fn event_for_client(event: ServerEvent, chat_deltas: bool) -> Option<ServerEvent> {
    match event {
        ServerEvent::ChatUpdated { .. } if chat_deltas => None,
        ServerEvent::WorkspaceChatsChanged {
            workspace_id,
            active,
            only_active_changed: true,
            ..
        } if chat_deltas => Some(ServerEvent::WorkspaceChatsChanged {
            workspace_id,
            active,
            archived: None,
            providers: None,
            only_active_changed: true,
        }),
        other => Some(other),
    }
}

/// Handles one client command and returns the event to send back to that client, if any.
///
/// Anything the socket does not know, including the commands that only exist as REST routes,
/// is answered with [`ServerEvent::CommandError`]; the session stays open.
fn handle_ws_command(
    bridge: &RemoteBridge,
    live: &mut Option<LiveChat>,
    raw_text: &str,
) -> Option<ServerEvent> {
    let cmd: ClientWsCommand = match serde_json::from_str(raw_text) {
        Ok(c) => c,
        Err(err) => {
            return Some(ServerEvent::CommandError {
                message: format!("Invalid command payload: {err}"),
            });
        }
    };
    let remote_cmd = match cmd {
        ClientWsCommand::Ping => return Some(ServerEvent::Pong),
        ClientWsCommand::WatchChat {
            watch,
            workspace_id,
            chat_id,
            base,
        } => {
            let sent = base.and_then(|id| bridge.take_live_base(&workspace_id, &chat_id, &id));
            *live = Some(LiveChat::new(watch, workspace_id, chat_id, sent));
            return None;
        }
        ClientWsCommand::UnwatchChat => {
            *live = None;
            return None;
        }
        ClientWsCommand::ConfirmChat { watch, seq } => {
            if let Some(live) = live {
                live.confirm(watch, seq);
            }
            return None;
        }
        ClientWsCommand::RefreshGit { workspace_id } => RemoteCommand::RefreshGit { workspace_id },
        ClientWsCommand::PilotControl {
            workspace_id,
            action,
        } => RemoteCommand::PilotControl {
            workspace_id,
            action,
        },
    };
    match bridge.send_command(remote_cmd) {
        Ok(()) => None,
        Err(message) => Some(ServerEvent::CommandError { message }),
    }
}

#[cfg(test)]
mod tests;
