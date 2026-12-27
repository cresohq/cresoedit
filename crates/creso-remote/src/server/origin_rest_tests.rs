//! The `Origin` check on state-changing REST routes against a running server (issue #213).

use std::error::Error;
use std::net::SocketAddr;

use crate::protocol::RemoteCommand;
use crate::server::tests::{http_request, pair_device};
use crate::{RemoteBridge, RemoteServerConfig, RemoteServerHandle};

type TestResult = Result<(), Box<dyn Error>>;

const HOST: &str = "192.168.1.5:4789";
const CANCEL_PATH: &str = "/api/v1/workspaces/ws-1/chats/c-1/cancel";

/// Starts a server, pairs a device, and runs `test` with the session token.
fn with_paired_server<F>(public_url: Option<&str>, test: F) -> TestResult
where
    F: AsyncFnOnce(SocketAddr, RemoteBridge, String) -> TestResult,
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
    let result = rt.block_on(async {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        test(addr, bridge, token).await
    });
    handle.stop();
    result
}

/// Sends a body-less request authenticated only by the session cookie, like a browser would.
async fn cookie_request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    token: &str,
    origin: Option<&str>,
) -> Result<String, Box<dyn Error>> {
    let origin_header = origin.map_or_else(String::new, |o| format!("Origin: {o}\r\n"));
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {HOST}\r\n{origin_header}Cookie: creso_remote_token={token}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    http_request(addr, &req).await
}

fn cancel_command() -> RemoteCommand {
    RemoteCommand::CancelTurn {
        workspace_id: String::from("ws-1"),
        chat_id: String::from("c-1"),
    }
}

#[test]
fn cancel_from_another_port_of_the_same_host_is_forbidden() -> TestResult {
    with_paired_server(None, async |addr, bridge, token| {
        let resp = cookie_request(
            addr,
            "POST",
            CANCEL_PATH,
            &token,
            Some("http://192.168.1.5:3000"),
        )
        .await?;
        assert!(resp.starts_with("HTTP/1.1 403"), "got {resp}");
        assert!(bridge.command_receiver().try_recv().is_err());
        Ok(())
    })
}

#[test]
fn every_body_less_route_rejects_a_foreign_origin() -> TestResult {
    with_paired_server(None, async |addr, bridge, token| {
        let routes = [
            ("POST", "/api/v1/workspaces/ws-1/chats/c-1/archive"),
            ("POST", "/api/v1/workspaces/ws-1/chats/c-1/restore"),
            ("POST", "/api/v1/workspaces/ws-1/chats/c-1/queue/p-1/send"),
            ("POST", "/api/v1/workspaces/ws-1/chats/c-1/queue/p-1/steer"),
            ("DELETE", "/api/v1/workspaces/ws-1/chats/c-1/queue/p-1"),
            (
                "POST",
                "/api/v1/workspaces/ws-1/chats/c-1/scheduled/p-1/send",
            ),
            ("DELETE", "/api/v1/workspaces/ws-1/chats/c-1/scheduled/p-1"),
            ("POST", "/api/v1/workspaces/ws-1/chats/c-1/background/stop"),
            (
                "POST",
                "/api/v1/workspaces/ws-1/chats/c-1/usage-limit/cancel",
            ),
            ("DELETE", "/api/v1/live/conversations/talk1"),
            ("POST", "/api/v1/logout"),
        ];
        for (method, path) in routes {
            let resp =
                cookie_request(addr, method, path, &token, Some("http://evil.example")).await?;
            assert!(resp.starts_with("HTTP/1.1 403"), "{method} {path}: {resp}");
        }
        assert!(bridge.command_receiver().try_recv().is_err());
        // Logout was rejected, so the session still works.
        let me = cookie_request(addr, "GET", "/api/v1/me", &token, None).await?;
        assert!(me.starts_with("HTTP/1.1 200"), "got {me}");
        Ok(())
    })
}

#[test]
fn same_origin_and_missing_origin_still_work() -> TestResult {
    with_paired_server(None, async |addr, bridge, token| {
        let same = format!("http://{HOST}");
        for origin in [Some(same.as_str()), None] {
            let resp = cookie_request(addr, "POST", CANCEL_PATH, &token, origin).await?;
            assert!(resp.starts_with("HTTP/1.1 202"), "{origin:?}: {resp}");
            assert_eq!(bridge.command_receiver().try_recv()?, cancel_command());
        }
        // Read-only requests are not checked.
        let me = cookie_request(
            addr,
            "GET",
            "/api/v1/me",
            &token,
            Some("http://evil.example"),
        )
        .await?;
        assert!(me.starts_with("HTTP/1.1 200"), "got {me}");
        Ok(())
    })
}

#[test]
fn configured_public_url_is_an_allowed_origin() -> TestResult {
    with_paired_server(
        Some("https://creso.example.com/"),
        async |addr, bridge, token| {
            let resp = cookie_request(
                addr,
                "POST",
                CANCEL_PATH,
                &token,
                Some("https://creso.example.com"),
            )
            .await?;
            assert!(resp.starts_with("HTTP/1.1 202"), "got {resp}");
            assert_eq!(bridge.command_receiver().try_recv()?, cancel_command());
            Ok(())
        },
    )
}
