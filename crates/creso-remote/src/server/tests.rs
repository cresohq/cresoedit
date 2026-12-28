pub(super) mod api_fixtures;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::protocol::{RemoteCommand, RemoteServerStatus, WorkspaceOverviewDto, WorkspaceSnapshot};
use crate::{RemoteBridge, RemoteServerConfig, RemoteServerHandle};

pub(super) async fn http_request(
    addr: SocketAddr,
    raw_request: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let mut stream = TcpStream::connect(addr).await?;
    stream.write_all(raw_request.as_bytes()).await?;
    stream.flush().await?;
    let mut response = String::new();
    stream.read_to_string(&mut response).await?;
    Ok(response)
}

fn seed_workspace(bridge: &RemoteBridge) {
    let mut workspaces = BTreeMap::new();
    workspaces.insert(
        String::from("ws-1"),
        WorkspaceSnapshot {
            overview: Some(WorkspaceOverviewDto {
                id: String::from("ws-1"),
                name: String::from("cresoedit"),
                path: String::from("/tmp/cresoedit"),
                active_chat_count: 1,
                archived_chat_count: 0,
                working_count: 0,
                approval_count: 0,
                error_count: 0,
                git_branch: Some(String::from("main")),
                git_dirty_count: 2,
                window_open: true,
                pinned: false,
            }),
            root_path: PathBuf::from("/tmp/cresoedit"),
            active_chats: Vec::new(),
            archived_chats: std::sync::Arc::default(),
            git: None,
            providers: Vec::new(),
        },
    );
    bridge.sync_workspaces(workspaces);
}

pub(super) async fn pair_device(
    addr: SocketAddr,
    bridge: &RemoteBridge,
    extra_headers: &str,
) -> Result<(String, String), Box<dyn std::error::Error>> {
    let challenge = bridge.start_pairing()?;
    let body = format!(
        r#"{{"code":"{}","device_label":"Test Phone"}}"#,
        challenge.code
    );
    let req = format!(
        "POST /api/v1/pair HTTP/1.1\r\nHost: localhost\r\n{extra_headers}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let resp = http_request(addr, &req).await?;
    let (_, json_body) = resp
        .split_once("\r\n\r\n")
        .ok_or("missing HTTP body separator")?;
    let parsed: serde_json::Value = serde_json::from_str(json_body)?;
    let token = parsed
        .get("token")
        .and_then(serde_json::Value::as_str)
        .ok_or("missing token in pair response")?
        .to_owned();
    Ok((resp, token))
}

#[test]
fn server_auth_pairing_and_commands_work_end_to_end() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
    seed_workspace(&bridge);

    let cfg = RemoteServerConfig {
        bind_addr: String::from("127.0.0.1"),
        port: 0,
        public_url: None,
    };
    let handle = RemoteServerHandle::start(&cfg, bridge.clone())?;
    let addr = handle.bound_addr();
    assert!(matches!(
        bridge.server_status(),
        RemoteServerStatus::Running { .. }
    ));

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    rt.block_on(async {
            let unauth = http_request(
                addr,
                "GET /api/v1/workspaces HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            )
            .await?;
            assert!(unauth.starts_with("HTTP/1.1 401"));

            let (pair_resp, token) = pair_device(addr, &bridge, "").await?;
            assert!(pair_resp.starts_with("HTTP/1.1 200"));
            let pair_lower = pair_resp.to_ascii_lowercase();
            assert!(pair_lower.contains("set-cookie: creso_remote_token="));
            // Plain HTTP in LAN must NOT set Secure so local networks work without nginx.
            assert!(!pair_lower.contains("; secure;"));

            // Reverse proxy HTTPS header MUST set Secure on cookie.
            let (https_pair_resp, _) =
                pair_device(addr, &bridge, "X-Forwarded-Proto: https\r\n").await?;
            assert!(https_pair_resp.to_ascii_lowercase().contains("; secure;"));

            let ws_req = format!(
                "GET /api/v1/workspaces HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
            );
            let ws_resp = http_request(addr, &ws_req).await?;
            assert!(ws_resp.starts_with("HTTP/1.1 200"));
            assert!(ws_resp.contains("cresoedit"));

            let themes_unauth = http_request(
                addr,
                "GET /api/v1/themes HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            )
            .await?;
            assert!(themes_unauth.starts_with("HTTP/1.1 401"));
            let themes_req = ws_req.replace("/api/v1/workspaces", "/api/v1/themes");
            let themes_resp = http_request(addr, &themes_req).await?;
            assert!(themes_resp.starts_with("HTTP/1.1 200"), "{themes_resp}");
            assert!(themes_resp.ends_with(r#"{"themes":[]}"#), "{themes_resp}");

            let prompt_body = r#"{"prompt":"Hello from phone"}"#;
            let prompt_req = format!(
                "POST /api/v1/workspaces/ws-1/chats/chat-1/prompt HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{prompt_body}",
                prompt_body.len()
            );
            assert!(
                http_request(addr, &prompt_req)
                    .await?
                    .starts_with("HTTP/1.1 202")
            );
            assert_eq!(
                bridge.command_receiver().try_recv()?,
                RemoteCommand::SendPrompt {
                    workspace_id: String::from("ws-1"),
                    chat_id: String::from("chat-1"),
                    prompt: String::from("Hello from phone"),
                    images: Vec::new(),
                    reply: None,
                }
            );

            bridge.set_allow_approvals(false);
            let perm_body = r#"{"request_id":"req-1","option_id":"allow"}"#;
            let perm_req = format!(
                "POST /api/v1/workspaces/ws-1/chats/chat-1/permission HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{perm_body}",
                perm_body.len()
            );
            assert!(
                http_request(addr, &perm_req)
                    .await?
                    .starts_with("HTTP/1.1 403")
            );

            // Raising a Claude chat's permissions answers prompts too; lowering them does not.
            let option_req = |value: &str| {
                let body = format!(r#"{{"option_id":"creso_permission","value":"{value}"}}"#);
                format!(
                    "POST /api/v1/workspaces/ws-1/chats/chat-1/config HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            };
            let raise = http_request(addr, &option_req("full_auto")).await?;
            assert!(raise.starts_with("HTTP/1.1 403"), "{raise}");
            let lower = http_request(addr, &option_req("ask")).await?;
            assert!(lower.starts_with("HTTP/1.1 202"), "{lower}");
            Ok::<(), Box<dyn std::error::Error>>(())
        })?;

    handle.stop();
    assert_eq!(bridge.server_status(), RemoteServerStatus::Stopped);
    Ok(())
}

#[test]
fn a_device_removed_during_its_upload_is_refused() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
    seed_workspace(&bridge);
    let config = RemoteServerConfig {
        bind_addr: String::from("127.0.0.1"),
        port: 0,
        public_url: None,
    };
    let handle = RemoteServerHandle::start(&config, bridge.clone())?;
    let addr = handle.bound_addr();
    let body = r#"{"request_id":"req-1","option_id":"allow"}"#;
    // The server asks for the body of `Expect: 100-continue` once the handler reads it.
    let head = |token: &str| {
        format!(
            "POST /api/v1/workspaces/ws-1/chats/chat-1/permission HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n",
            body.len()
        )
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let stranger = http_request(addr, &head("unknown")).await?;
            assert!(stranger.starts_with("HTTP/1.1 401"), "{stranger}");

            let (_, token) = pair_device(addr, &bridge, "").await?;
            let mut stream = TcpStream::connect(addr).await?;
            stream.write_all(head(&token).as_bytes()).await?;
            let mut asked = [0; 25];
            stream.read_exact(&mut asked).await?;
            assert_eq!(&asked, b"HTTP/1.1 100 Continue\r\n\r\n");
            bridge.revoke_all_devices();
            stream.write_all(body.as_bytes()).await?;
            let mut answer = String::new();
            stream.read_to_string(&mut answer).await?;
            assert!(answer.starts_with("HTTP/1.1 401"), "{answer}");
            assert!(bridge.command_receiver().try_recv().is_err());
            Ok::<(), Box<dyn std::error::Error>>(())
        })?;
    handle.stop();
    Ok(())
}
