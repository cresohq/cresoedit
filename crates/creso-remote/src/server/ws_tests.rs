//! WebSocket sessions against a running server: revoke, logout, the `Origin` check, and unknown commands.

use std::error::Error;
use std::future::Future;
use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use crate::live::tests::{apply, chat, sync};
use crate::server::tests::{http_request, pair_device};
use crate::ws::CLOSE_CODE_REVOKED;
use crate::{RemoteBridge, RemoteServerConfig, RemoteServerHandle};

pub(super) type TestResult = Result<(), Box<dyn Error>>;
pub(super) type Socket = WebSocketStream<TcpStream>;

pub(super) const WAIT: Duration = Duration::from_secs(5);

/// Starts a server on an ephemeral port and runs `test` against it.
pub(super) fn with_server<F, Fut>(public_url: Option<&str>, test: F) -> TestResult
where
    F: FnOnce(SocketAddr, RemoteBridge) -> Fut,
    Fut: Future<Output = TestResult>,
{
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
    let cfg = RemoteServerConfig {
        bind_addr: String::from("127.0.0.1"),
        port: 0,
        public_url: public_url.map(str::to_owned),
    };
    let handle = RemoteServerHandle::start(&cfg, bridge.clone())?;
    let addr = handle.bound_addr();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = rt.block_on(test(addr, bridge));
    handle.stop();
    result
}

async fn connect(addr: SocketAddr, token: &str, origin: Option<&str>) -> Result<Socket, WsError> {
    connect_to(&format!("ws://{addr}/api/v1/ws"), addr, token, origin).await
}

pub(super) async fn connect_to(
    url: &str,
    addr: SocketAddr,
    token: &str,
    origin: Option<&str>,
) -> Result<Socket, WsError> {
    let mut request = url.into_client_request()?;
    let headers = request.headers_mut();
    if let Ok(value) = HeaderValue::from_str(&format!("Bearer {token}")) {
        headers.insert("Authorization", value);
    }
    if let Some(origin) = origin
        && let Ok(value) = HeaderValue::from_str(origin)
    {
        headers.insert("Origin", value);
    }
    let stream = TcpStream::connect(addr).await.map_err(WsError::Io)?;
    let (socket, _) = tokio_tungstenite::client_async(request, stream).await?;
    Ok(socket)
}

/// Connects and waits for the `resync` event every session starts with.
async fn connect_live(
    addr: SocketAddr,
    token: &str,
    origin: Option<&str>,
) -> Result<Socket, Box<dyn Error>> {
    let mut socket = connect(addr, token, origin).await?;
    let first = next_text(&mut socket).await?;
    assert!(first.contains(r#""type":"resync""#), "got {first}");
    Ok(socket)
}

async fn next_text(socket: &mut Socket) -> Result<String, Box<dyn Error>> {
    loop {
        match tokio::time::timeout(WAIT, socket.next()).await? {
            Some(Ok(Message::Text(text))) => return Ok(text.to_string()),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            other => return Err(format!("expected a text message, got {other:?}").into()),
        }
    }
}

/// Waits for the server's close frame and returns its code.
pub(super) async fn close_code(socket: &mut Socket) -> Result<u16, Box<dyn Error>> {
    loop {
        match tokio::time::timeout(WAIT, socket.next()).await? {
            Some(Ok(Message::Close(Some(frame)))) => return Ok(u16::from(frame.code)),
            Some(Ok(Message::Text(_) | Message::Ping(_) | Message::Pong(_))) => {}
            other => return Err(format!("expected a close frame, got {other:?}").into()),
        }
    }
}

/// A live session still answers commands.
async fn assert_alive(socket: &mut Socket) -> TestResult {
    socket
        .send(Message::Text(r#"{"type":"ping"}"#.into()))
        .await?;
    assert_eq!(next_text(socket).await?, r#"{"type":"pong"}"#);
    Ok(())
}

async fn wait_for_clients(bridge: &RemoteBridge, expected: usize) -> TestResult {
    let deadline = tokio::time::Instant::now() + WAIT;
    while bridge.connected_clients() != expected {
        if tokio::time::Instant::now() > deadline {
            return Err(format!("still {} clients", bridge.connected_clients()).into());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Ok(())
}

pub(super) fn device_id_of(bridge: &RemoteBridge, index: usize) -> Result<String, Box<dyn Error>> {
    Ok(bridge
        .list_devices()
        .get(index)
        .ok_or("missing device")?
        .id
        .clone())
}

#[test]
fn revoke_closes_the_live_session_of_that_device_only() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let (_, token_a) = pair_device(addr, &bridge, "").await?;
        let (_, token_b) = pair_device(addr, &bridge, "").await?;
        let mut socket_a = connect_live(addr, &token_a, None).await?;
        let mut socket_b = connect_live(addr, &token_b, None).await?;
        wait_for_clients(&bridge, 2).await?;

        assert!(bridge.revoke_device(&device_id_of(&bridge, 0)?));

        assert_eq!(close_code(&mut socket_a).await?, CLOSE_CODE_REVOKED);
        assert_alive(&mut socket_b).await?;
        wait_for_clients(&bridge, 1).await?;

        // The revoked token cannot open a new session.
        match connect(addr, &token_a, None).await {
            Err(WsError::Http(resp)) => assert_eq!(resp.status().as_u16(), 401),
            other => return Err(format!("expected 401, got {other:?}").into()),
        }
        Ok(())
    })
}

#[test]
fn revoke_all_closes_every_session() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let (_, token_a) = pair_device(addr, &bridge, "").await?;
        let (_, token_b) = pair_device(addr, &bridge, "").await?;
        let mut socket_a = connect_live(addr, &token_a, None).await?;
        let mut socket_b = connect_live(addr, &token_b, None).await?;

        bridge.revoke_all_devices();

        assert_eq!(close_code(&mut socket_a).await?, CLOSE_CODE_REVOKED);
        assert_eq!(close_code(&mut socket_b).await?, CLOSE_CODE_REVOKED);
        wait_for_clients(&bridge, 0).await?;
        Ok(())
    })
}

#[test]
fn logout_unpairs_the_device_and_closes_its_sessions() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let (_, token_a) = pair_device(addr, &bridge, "").await?;
        let (_, token_b) = pair_device(addr, &bridge, "").await?;
        let mut socket_a = connect_live(addr, &token_a, None).await?;
        let mut socket_b = connect_live(addr, &token_b, None).await?;

        let logout = format!(
            "POST /api/v1/logout HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token_a}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let resp = http_request(addr, &logout).await?;
        assert!(resp.starts_with("HTTP/1.1 200"));
        assert!(resp.to_ascii_lowercase().contains("max-age=0"));

        assert_eq!(close_code(&mut socket_a).await?, CLOSE_CODE_REVOKED);
        assert_alive(&mut socket_b).await?;
        assert_eq!(bridge.list_devices().len(), 1);
        Ok(())
    })
}

#[test]
fn handshake_checks_the_origin_header() -> TestResult {
    with_server(
        Some("https://creso.example.com/"),
        |addr, bridge| async move {
            let (_, token) = pair_device(addr, &bridge, "").await?;

            // Absent: native clients and tests.
            let mut socket = connect_live(addr, &token, None).await?;
            assert_alive(&mut socket).await?;

            // Matches the request's Host.
            let own_origin = format!("http://{addr}");
            let mut socket = connect_live(addr, &token, Some(&own_origin)).await?;
            assert_alive(&mut socket).await?;

            // Matches the configured public URL.
            let mut socket = connect_live(addr, &token, Some("https://creso.example.com")).await?;
            assert_alive(&mut socket).await?;

            // Another service on the same host.
            let foreign = format!("http://{}:1", addr.ip());
            for origin in [foreign.as_str(), "https://evil.example", "null"] {
                match connect(addr, &token, Some(origin)).await {
                    Err(WsError::Http(resp)) => assert_eq!(resp.status().as_u16(), 403),
                    other => return Err(format!("expected 403 for {origin}, got {other:?}").into()),
                }
            }
            Ok(())
        },
    )
}

#[test]
fn unknown_command_is_answered_without_closing_the_session() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let mut socket = connect_live(addr, &token, None).await?;

        // Prompts go through REST; the socket answers with an error and stays open.
        let prompt = r#"{"type":"send_prompt","workspace_id":"w","chat_id":"c","prompt":"hi"}"#;
        socket.send(Message::Text(prompt.into())).await?;
        let reply = next_text(&mut socket).await?;
        assert!(reply.contains(r#""type":"command_error""#), "got {reply}");
        assert!(bridge.command_receiver().try_recv().is_err());

        assert_alive(&mut socket).await
    })
}

#[test]
fn a_client_close_is_answered() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let mut socket = connect_live(addr, &token, None).await?;
        socket.close(None).await?;
        loop {
            match tokio::time::timeout(WAIT, socket.next()).await? {
                Some(Ok(Message::Close(_))) | None => break,
                Some(Ok(_)) => {}
                Some(Err(err)) => return Err(format!("close was not answered: {err}").into()),
            }
        }
        wait_for_clients(&bridge, 0).await?;
        Ok(())
    })
}

async fn next_event(socket: &mut Socket) -> Result<Value, Box<dyn Error>> {
    Ok(serde_json::from_str(&next_text(socket).await?)?)
}

#[test]
fn an_open_chat_is_followed_from_the_loaded_state() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        sync(&bridge, chat(&["question", "Hel"]));

        let url = format!("ws://{addr}/api/v1/ws?chat_deltas=1");
        let mut socket = connect_to(&url, addr, &token, None).await?;
        let resync = next_event(&mut socket).await?;
        assert_eq!(resync.get("chat_deltas"), Some(&Value::Bool(true)));

        let request = format!(
            "GET /api/v1/workspaces/w/chats/c?live=1 HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
        );
        let response = http_request(addr, &request).await?;
        let (_, body) = response.split_once("\r\n\r\n").ok_or("no body")?;
        let mut detail: Value = serde_json::from_str(body)?;
        let base = detail
            .as_object_mut()
            .and_then(|detail| detail.remove("live_base"))
            .ok_or("no live_base")?;

        // Changed between loading and following: nothing may get lost.
        sync(&bridge, chat(&["question", "Hello"]));
        let watch = json!({
            "type": "watch_chat", "watch": 1, "workspace_id": "w", "chat_id": "c", "base": base,
        });
        socket.send(Message::Text(watch.to_string().into())).await?;

        // Only the open chat's difference arrives, never a `chat_updated` with the whole chat.
        let mut texts = vec!["question", "Hello world"];
        loop {
            let event = next_event(&mut socket).await?;
            match event.get("type").and_then(Value::as_str) {
                Some("workspace_chats_changed") => continue,
                Some("chat_delta") => {}
                _ => return Err(format!("unexpected {event}").into()),
            }
            let patch = event.get("patch").ok_or("no patch")?;
            detail = apply(&detail, patch).ok_or("patch does not fit")?;
            if texts.is_empty() {
                break;
            }
            sync(&bridge, chat(&texts));
            texts.clear();
        }
        assert_eq!(
            detail,
            serde_json::to_value(chat(&["question", "Hello world"]))?
        );
        Ok(())
    })
}

#[test]
fn clients_without_deltas_still_get_whole_chats() -> TestResult {
    with_server(None, |addr, bridge| async move {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let mut socket = connect_live(addr, &token, None).await?;
        sync(&bridge, chat(&["hi"]));
        loop {
            let event = next_event(&mut socket).await?;
            if event.get("type").and_then(Value::as_str) == Some("chat_updated") {
                return Ok(());
            }
        }
    })
}
