use crate::server::queue_tests::seed_scheduled;
use crate::server::tests::{http_request, pair_device};
use crate::{RemoteBridge, RemoteCommand, RemoteServerConfig, RemoteServerHandle};

fn mark_request(chat_id: &str, marked: bool, token: Option<&str>) -> String {
    let auth = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    let body = format!("{{\"marked\":{marked}}}");
    format!(
        "POST /api/v1/workspaces/ws-1/chats/{chat_id}/mark HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[test]
fn a_paired_phone_sets_and_clears_the_mark_of_an_active_chat()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    seed_scheduled(&bridge, Vec::new());
    let handle = RemoteServerHandle::start(
        &RemoteServerConfig {
            bind_addr: String::from("127.0.0.1"),
            port: 0,
            public_url: None,
        },
        bridge.clone(),
    )?;
    let addr = handle.bound_addr();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let denied = http_request(addr, &mark_request("chat-1", true, None)).await?;
        assert!(denied.starts_with("HTTP/1.1 401"));
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let auth = Some(token.as_str());
        let missing = http_request(addr, &mark_request("gone", true, auth)).await?;
        assert!(missing.starts_with("HTTP/1.1 404"));
        assert!(bridge.command_receiver().is_empty());
        for marked in [true, false] {
            let accepted = http_request(addr, &mark_request("chat-1", marked, auth)).await?;
            assert!(accepted.starts_with("HTTP/1.1 202"));
            assert_eq!(
                bridge.command_receiver().try_recv()?,
                RemoteCommand::SetChatMarked {
                    workspace_id: String::from("ws-1"),
                    chat_id: String::from("chat-1"),
                    marked,
                }
            );
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    handle.stop();
    Ok(())
}
