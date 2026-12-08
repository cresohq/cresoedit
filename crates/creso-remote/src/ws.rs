//! WebSocket session loop and client command dispatch for `/api/v1/ws`.

use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket};
use futures_util::{SinkExt, StreamExt};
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

/// Runs an authenticated bidirectional WebSocket session until close, error, or until the
/// device is revoked.
pub(crate) async fn run_ws_session(
    socket: WebSocket,
    bridge: RemoteBridge,
    device: AuthenticatedDevice,
) {
    let _client = ClientGuard::new(&bridge);
    debug!(device_id = %device.id, device_label = %device.label, "Remote WebSocket connected");

    let (mut ws_tx, mut ws_rx) = socket.split();
    // Subscribed before the check below, so a revoke during the handshake cannot be missed.
    let mut revoked_rx = bridge.subscribe_revocations();
    if !bridge.is_device_paired(&device.id) {
        let _ = ws_tx.send(revoked_close()).await;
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
            // Checked first, so no event or command is handled once a revoke was announced.
            biased;
            changed = revoked_rx.changed() => {
                if changed.is_err() || !bridge.is_device_paired(&device.id) {
                    debug!(device_id = %device.id, "Closing Remote WebSocket of a revoked device");
                    let _ = ws_tx.send(revoked_close()).await;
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
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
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
fn handle_ws_command(bridge: &RemoteBridge, raw_text: &str) -> Option<ServerEvent> {
    let cmd: ClientWsCommand = match serde_json::from_str(raw_text) {
        Ok(c) => c,
        Err(err) => {
            return Some(ServerEvent::CommandError {
                message: format!("Invalid command payload: {err}"),
            });
        }
    };
    if cmd == ClientWsCommand::Ping {
        return Some(ServerEvent::Pong);
    }

    let remote_cmd = match convert_ws_command(cmd, bridge.allow_approvals()) {
        Ok(c) => c,
        Err(message) => return Some(ServerEvent::CommandError { message }),
    };

    if let Err(message) = bridge.send_command(remote_cmd) {
        return Some(ServerEvent::CommandError { message });
    }
    None
}

fn require_approvals(allow_approvals: bool) -> Result<(), String> {
    if allow_approvals {
        Ok(())
    } else {
        Err(String::from(
            "Remote approvals are disabled in CresoEdit settings",
        ))
    }
}

const fn pilot_command(workspace_id: String, action: crate::pilot::PilotControl) -> RemoteCommand {
    RemoteCommand::PilotControl {
        workspace_id,
        action,
    }
}

fn create_chat_command(cmd: ClientWsCommand) -> Result<RemoteCommand, String> {
    let ClientWsCommand::CreateChat {
        workspace_id,
        provider,
        profile_id,
        model_id,
        initial_prompt,
        thinking,
    } = cmd
    else {
        return Err(String::from("Not a create-chat command"));
    };
    Ok(RemoteCommand::CreateChat {
        workspace_id,
        provider,
        profile_id,
        model_id,
        initial_prompt,
        thinking,
    })
}

fn convert_ws_command(
    cmd: ClientWsCommand,
    allow_approvals: bool,
) -> Result<RemoteCommand, String> {
    match cmd {
        ClientWsCommand::Ping => Err(String::from("Ping is answered by the socket")),
        ClientWsCommand::SendPrompt {
            workspace_id,
            chat_id,
            prompt,
        } => {
            if prompt.trim().is_empty() {
                return Err(String::from("Prompt cannot be empty"));
            }
            Ok(RemoteCommand::SendPrompt {
                workspace_id,
                chat_id,
                prompt,
            })
        }
        ClientWsCommand::CancelTurn {
            workspace_id,
            chat_id,
        } => Ok(RemoteCommand::CancelTurn {
            workspace_id,
            chat_id,
        }),
        ClientWsCommand::RespondPermission {
            workspace_id,
            chat_id,
            request_id,
            option_id,
        } => {
            require_approvals(allow_approvals)?;
            Ok(RemoteCommand::RespondPermission {
                workspace_id,
                chat_id,
                request_id,
                option_id,
            })
        }
        ClientWsCommand::RespondPlan {
            workspace_id,
            chat_id,
            request_id,
            accepted,
            reason,
        } => {
            require_approvals(allow_approvals)?;
            Ok(RemoteCommand::RespondPlan {
                workspace_id,
                chat_id,
                request_id,
                accepted,
                reason,
            })
        }
        ClientWsCommand::SetConfigOption {
            workspace_id,
            chat_id,
            option_id,
            value,
        } => Ok(RemoteCommand::SetConfigOption {
            workspace_id,
            chat_id,
            option_id,
            value,
        }),
        create @ ClientWsCommand::CreateChat { .. } => create_chat_command(create),
        ClientWsCommand::RestoreArchivedChat {
            workspace_id,
            chat_id,
        } => Ok(RemoteCommand::RestoreArchivedChat {
            workspace_id,
            chat_id,
            reply: None,
        }),
        ClientWsCommand::ArchiveChat {
            workspace_id,
            chat_id,
        } => Ok(RemoteCommand::ArchiveChat {
            workspace_id,
            chat_id,
        }),
        ClientWsCommand::PilotControl {
            workspace_id: id,
            action,
        } => Ok(pilot_command(id, action)),
        ClientWsCommand::RefreshGit { workspace_id } => {
            Ok(RemoteCommand::RefreshGit { workspace_id })
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::protocol::ServerEvent;
    use crate::state::RemoteBridge;

    use super::{handle_ws_command, resync_event};

    fn bridge() -> Result<(tempfile::TempDir, RemoteBridge), std::io::Error> {
        let dir = tempfile::tempdir()?;
        let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
        Ok((dir, bridge))
    }

    #[test]
    fn ping_is_answered_with_pong() -> Result<(), Box<dyn std::error::Error>> {
        let (_dir, bridge) = bridge()?;
        let reply = handle_ws_command(&bridge, r#"{"type":"ping"}"#);
        assert!(matches!(reply, Some(ServerEvent::Pong)));
        assert_eq!(
            serde_json::to_string(&ServerEvent::Pong)?,
            r#"{"type":"pong"}"#
        );
        Ok(())
    }

    #[test]
    fn resync_event_carries_the_workspace_list() -> Result<(), Box<dyn std::error::Error>> {
        let (_dir, bridge) = bridge()?;
        let event = resync_event(&bridge);
        let ServerEvent::Resync { workspaces } = &event else {
            return Err("expected a resync event".into());
        };
        assert_eq!(workspaces.len(), bridge.list_workspaces().len());
        let json = serde_json::to_value(&event)?;
        assert_eq!(json.get("type").and_then(|t| t.as_str()), Some("resync"));
        assert!(
            json.get("workspaces")
                .is_some_and(serde_json::Value::is_array)
        );
        Ok(())
    }

    #[test]
    fn invalid_payload_still_reports_an_error() -> Result<(), Box<dyn std::error::Error>> {
        let (_dir, bridge) = bridge()?;
        let reply = handle_ws_command(&bridge, "not json");
        assert!(matches!(reply, Some(ServerEvent::CommandError { .. })));
        Ok(())
    }
}
