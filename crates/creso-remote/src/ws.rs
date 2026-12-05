//! WebSocket session loop and client command dispatch for `/api/v1/ws`.

use std::time::Duration;

use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use tracing::debug;

use crate::auth::AuthenticatedDevice;
use crate::protocol::{ClientWsCommand, RemoteCommand, ServerEvent};
use crate::state::RemoteBridge;

/// WebSocket keepalive ping interval.
const WS_PING_INTERVAL: Duration = Duration::from_secs(25);

/// Runs an authenticated bidirectional WebSocket session until close or error.
pub(crate) async fn run_ws_session(
    socket: WebSocket,
    bridge: RemoteBridge,
    device: AuthenticatedDevice,
) {
    bridge.increment_clients();
    debug!(device_id = %device.id, device_label = %device.label, "Remote WebSocket connected");

    let (mut ws_tx, mut ws_rx) = socket.split();
    let mut events_rx = bridge.subscribe_events();
    let mut ping_ticker = tokio::time::interval(WS_PING_INTERVAL);

    let init_event = ServerEvent::WorkspacesUpdated {
        workspaces: bridge.list_workspaces(),
    };
    if let Ok(text) = serde_json::to_string(&init_event)
        && ws_tx.send(Message::Text(text.into())).await.is_err()
    {
        bridge.decrement_clients();
        return;
    }

    loop {
        tokio::select! {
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
                        let resync = ServerEvent::WorkspacesUpdated {
                            workspaces: bridge.list_workspaces(),
                        };
                        if let Ok(text) = serde_json::to_string(&resync)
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
                        if let Some(err_event) = handle_ws_command(&bridge, text.as_str())
                            && let Ok(payload) = serde_json::to_string(&err_event)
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

    bridge.decrement_clients();
    debug!(device_id = %device.id, "Remote WebSocket disconnected");
}

fn handle_ws_command(bridge: &RemoteBridge, raw_text: &str) -> Option<ServerEvent> {
    let cmd: ClientWsCommand = match serde_json::from_str(raw_text) {
        Ok(c) => c,
        Err(err) => {
            return Some(ServerEvent::CommandError {
                message: format!("Invalid command payload: {err}"),
            });
        }
    };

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

fn convert_ws_command(
    cmd: ClientWsCommand,
    allow_approvals: bool,
) -> Result<RemoteCommand, String> {
    match cmd {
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
        ClientWsCommand::CreateChat {
            workspace_id,
            provider,
            profile_id,
            model_id,
            initial_prompt,
        } => Ok(RemoteCommand::CreateChat {
            workspace_id,
            provider,
            profile_id,
            model_id,
            initial_prompt,
        }),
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
