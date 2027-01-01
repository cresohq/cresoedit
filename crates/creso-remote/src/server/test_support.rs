//! A running server for the tests, and the requests a phone sends to it.

use std::error::Error;
use std::net::SocketAddr;

use crate::{RemoteBridge, RemoteServerConfig, RemoteServerHandle, RemoteServerStatus};

/// Runs `test` against a server of its own on a free port.
pub(super) fn serve<F>(
    allow_approvals: bool,
    public_url: Option<&str>,
    test: F,
) -> Result<(), Box<dyn Error>>
where
    F: AsyncFnOnce(SocketAddr, RemoteBridge) -> Result<(), Box<dyn Error>>,
{
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), allow_approvals);
    let config = RemoteServerConfig {
        bind_addr: String::from("127.0.0.1"),
        port: 0,
        public_url: public_url.map(str::to_owned),
        smart_relay: None,
    };
    let handle = RemoteServerHandle::start(&config, bridge.clone())?;
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(test(handle.bound_addr(), bridge.clone()));
    handle.stop();
    assert_eq!(bridge.server_status(), RemoteServerStatus::Stopped);
    result
}

/// A request with an optional JSON body, signed in when there is a `token`.
pub(super) fn request(
    method: &str,
    path: &str,
    token: Option<&str>,
    json_body: Option<&str>,
) -> String {
    let auth = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    let content_type = json_body.map_or("", |_| "Content-Type: application/json\r\n");
    let body = json_body.unwrap_or_default();
    format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{auth}{content_type}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}
