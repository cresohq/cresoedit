//! Regression tests ensuring [`RemoteServerHandle::stop`] finishes promptly even when host
//! command replies never arrive, clients hold incomplete HTTP headers, or WebSocket clients stay open.

use std::collections::BTreeMap;
use std::error::Error;
use std::sync::Arc;
use std::time::{Duration, Instant};

use creso_agents::{StoredChat, UsageSnapshot, WorkspaceChatStore};
use futures_util::StreamExt;
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

use crate::server::tests::{http_request, pair_device};
use crate::{
    ArchivedChatSnapshot, RemoteBridge, RemoteCommand, RemoteServerConfig, RemoteServerHandle,
    RemoteServerStatus, WorkspaceSnapshot,
};

type TestResult = Result<(), Box<dyn Error>>;

/// Strict upper bound for shutdown tests (well below the 45s/90s handler waits).
const MAX_STOP_DURATION: Duration = Duration::from_secs(5);

fn local_config() -> RemoteServerConfig {
    RemoteServerConfig {
        bind_addr: String::from("127.0.0.1"),
        port: 0,
        public_url: None,
    }
}

fn archive_snapshot() -> Result<WorkspaceSnapshot, Box<dyn Error>> {
    let mut store = WorkspaceChatStore::default();
    let stored: StoredChat = serde_json::from_value(json!({
        "id": "archived-1",
        "provider": "codex",
        "profile_label": "Default",
        "title": "Archived chat",
        "cwd": "/tmp/shutdown-test",
        "messages": [],
        "usage": UsageSnapshot::default(),
        "archived": true,
        "updated_at_secs": 1
    }))?;
    store.upsert(stored);
    let transcript = store
        .archived_chat("archived-1")
        .ok_or("missing archived chat transcript")?
        .clone();
    Ok(WorkspaceSnapshot {
        overview: Some(serde_json::from_value(json!({
            "id": "ws-1", "name": "Shutdown test", "path": "/tmp/shutdown-test",
            "active_chat_count": 0, "archived_chat_count": 1, "working_count": 0,
            "approval_count": 0, "error_count": 0, "git_dirty_count": 0,
            "window_open": false, "pinned": true
        }))?),
        archived_chats: Arc::new(vec![ArchivedChatSnapshot {
            summary: serde_json::from_value(json!({
                "chat_id": "archived-1", "workspace_id": "ws-1",
                "provider": "codex", "provider_label": "Codex", "profile_label": "Default",
                "title": "Archived chat", "run_state": "idle", "has_pending_permission": false,
                "has_pending_plan": false, "archived": true, "message_count": 0, "updated_at_secs": 1
            }))?,
            transcript,
        }]),
        ..WorkspaceSnapshot::default()
    })
}

#[test]
fn stop_finishes_promptly_with_unanswered_models_request() -> TestResult {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
    bridge.sync_workspaces(BTreeMap::from([(
        String::from("ws-1"),
        WorkspaceSnapshot::default(),
    )]));
    let handle = RemoteServerHandle::start(&local_config(), bridge.clone())?;
    let addr = handle.bound_addr();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    let (response, stop_elapsed) = rt.block_on(async {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let commands = bridge.command_receiver();
        let req = format!(
            "GET /api/v1/workspaces/ws-1/providers/codex/models HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
        );
        let (response, stop_result) = tokio::join!(http_request(addr, &req), async {
            let held_command =
                tokio::time::timeout(Duration::from_secs(2), commands.recv()).await??;
            assert!(matches!(
                held_command,
                RemoteCommand::ListProviderModels { .. }
            ));
            let stop_started = Instant::now();
            tokio::task::spawn_blocking(move || handle.stop()).await?;
            let elapsed = stop_started.elapsed();
            // Keep the command (and its reply sender) alive until after shutdown completes.
            drop(held_command);
            Ok::<Duration, Box<dyn Error>>(elapsed)
        });
        Ok::<(String, Duration), Box<dyn Error>>((response?, stop_result?))
    })?;

    assert!(
        stop_elapsed < MAX_STOP_DURATION,
        "handle.stop() took {stop_elapsed:?} with an unanswered models request"
    );
    assert!(
        response.starts_with("HTTP/1.1 503"),
        "expected 503 on shutdown, got: {response}"
    );
    assert_eq!(bridge.server_status(), RemoteServerStatus::Stopped);
    Ok(())
}

#[test]
fn stop_finishes_promptly_with_unanswered_restore_request() -> TestResult {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
    bridge.sync_workspaces(BTreeMap::from([(
        String::from("ws-1"),
        archive_snapshot()?,
    )]));
    let handle = RemoteServerHandle::start(&local_config(), bridge.clone())?;
    let addr = handle.bound_addr();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    let (response, stop_elapsed) = rt.block_on(async {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let commands = bridge.command_receiver();
        let req = format!(
            "POST /api/v1/workspaces/ws-1/chats/archived-1/restore HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let (response, stop_result) = tokio::join!(http_request(addr, &req), async {
            let held_command =
                tokio::time::timeout(Duration::from_secs(2), commands.recv()).await??;
            assert!(matches!(
                held_command,
                RemoteCommand::RestoreArchivedChat { .. }
            ));
            let stop_started = Instant::now();
            tokio::task::spawn_blocking(move || handle.stop()).await?;
            let elapsed = stop_started.elapsed();
            drop(held_command);
            Ok::<Duration, Box<dyn Error>>(elapsed)
        });
        Ok::<(String, Duration), Box<dyn Error>>((response?, stop_result?))
    })?;

    assert!(
        stop_elapsed < MAX_STOP_DURATION,
        "handle.stop() took {stop_elapsed:?} with an unanswered restore request"
    );
    assert!(
        response.starts_with("HTTP/1.1 503"),
        "expected 503 on shutdown, got: {response}"
    );
    assert_eq!(bridge.server_status(), RemoteServerStatus::Stopped);
    Ok(())
}

#[test]
fn stop_finishes_promptly_with_half_sent_http_headers() -> TestResult {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
    let handle = RemoteServerHandle::start(&local_config(), bridge.clone())?;
    let addr = handle.bound_addr();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    let stop_elapsed = rt.block_on(async {
        let mut stream = TcpStream::connect(addr).await?;
        stream
            .write_all(b"GET /api/v1/health HTTP/1.1\r\nHost: x\r\n")
            .await?;
        stream.flush().await?;
        // Let the server accept the connection and block waiting for the terminating CRLF.
        tokio::time::sleep(Duration::from_millis(50)).await;

        let stop_started = Instant::now();
        tokio::task::spawn_blocking(move || handle.stop()).await?;
        let elapsed = stop_started.elapsed();
        drop(stream);
        Ok::<Duration, Box<dyn Error>>(elapsed)
    })?;

    assert!(
        stop_elapsed < MAX_STOP_DURATION,
        "handle.stop() took {stop_elapsed:?} with a half-sent HTTP request head"
    );
    assert_eq!(bridge.server_status(), RemoteServerStatus::Stopped);
    Ok(())
}

#[test]
fn stop_closes_open_websocket_promptly() -> TestResult {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
    let handle = RemoteServerHandle::start(&local_config(), bridge.clone())?;
    let addr = handle.bound_addr();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    let stop_elapsed = rt.block_on(async {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let mut request = format!("ws://{addr}/api/v1/ws").into_client_request()?;
        if let Ok(value) = HeaderValue::from_str(&format!("Bearer {token}")) {
            request.headers_mut().insert("Authorization", value);
        }
        let tcp = TcpStream::connect(addr).await?;
        let (mut socket, _) = tokio_tungstenite::client_async(request, tcp).await?;

        // Wait for the initial resync message so the WebSocket session is active.
        let first = tokio::time::timeout(Duration::from_secs(2), socket.next()).await?;
        assert!(matches!(first, Some(Ok(Message::Text(_)))));

        let stop_started = Instant::now();
        tokio::task::spawn_blocking(move || handle.stop()).await?;
        let elapsed = stop_started.elapsed();
        drop(socket);
        Ok::<Duration, Box<dyn Error>>(elapsed)
    })?;

    assert!(
        stop_elapsed < MAX_STOP_DURATION,
        "handle.stop() took {stop_elapsed:?} with an open WebSocket connection"
    );
    assert_eq!(bridge.connected_clients(), 0);
    assert_eq!(bridge.server_status(), RemoteServerStatus::Stopped);
    Ok(())
}
