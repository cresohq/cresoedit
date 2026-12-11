use std::collections::BTreeMap;

use serde_json::json;

use crate::server::tests::{http_request, pair_device};
use crate::{
    ChatDetailDto, RemoteBridge, RemoteCommand, RemoteServerConfig, RemoteServerHandle,
    WorkspaceSnapshot,
};

fn seed_chat(
    bridge: &RemoteBridge,
    continue_at_secs: Option<u64>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut chat: ChatDetailDto = serde_json::from_value(json!({
        "summary": {
            "chat_id": "chat-1", "workspace_id": "ws-1", "provider": "claude",
            "provider_label": "Claude Code", "profile_label": "", "title": "Build",
            "run_state": "error", "has_pending_permission": false, "has_pending_plan": false,
            "archived": false, "message_count": 1, "updated_at_secs": 0,
            "last_error": "You've hit your usage limit."
        },
        "messages": [], "models": [], "config_options": [], "queued_prompts": [],
        "usage": creso_agents::UsageSnapshot::default()
    }))?;
    chat.summary.usage_limit_continue_at_secs = continue_at_secs;
    bridge.sync_workspaces(BTreeMap::from([(
        String::from("ws-1"),
        WorkspaceSnapshot {
            active_chats: vec![chat],
            ..WorkspaceSnapshot::default()
        },
    )]));
    Ok(())
}

fn cancel_request(chat_id: &str, token: Option<&str>) -> String {
    let auth = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    format!(
        "POST /api/v1/workspaces/ws-1/chats/{chat_id}/usage-limit/cancel HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

#[test]
fn cancels_waiting_usage_limit_continue_and_rejects_idle_chats()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    seed_chat(&bridge, Some(1_800_000_000))?;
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
        let status = |response: String| response.get(..12).map(str::to_owned);
        assert_eq!(
            status(http_request(addr, &cancel_request("chat-1", None)).await?),
            Some(String::from("HTTP/1.1 401"))
        );
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let auth = Some(token.as_str());
        assert_eq!(
            status(http_request(addr, &cancel_request("other", auth)).await?),
            Some(String::from("HTTP/1.1 404"))
        );
        assert!(bridge.command_receiver().is_empty());
        assert_eq!(
            status(http_request(addr, &cancel_request("chat-1", auth)).await?),
            Some(String::from("HTTP/1.1 202"))
        );
        assert_eq!(
            bridge.command_receiver().try_recv()?,
            RemoteCommand::CancelUsageLimitContinue {
                workspace_id: String::from("ws-1"),
                chat_id: String::from("chat-1"),
            }
        );

        // Once no wait is active, endpoint returns 404.
        seed_chat(&bridge, None)?;
        assert_eq!(
            status(http_request(addr, &cancel_request("chat-1", auth)).await?),
            Some(String::from("HTTP/1.1 404"))
        );
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    handle.stop();
    Ok(())
}
