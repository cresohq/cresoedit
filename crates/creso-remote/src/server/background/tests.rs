use std::collections::BTreeMap;

use serde_json::json;

use crate::server::tests::{http_request, pair_device};
use crate::{
    BackgroundTaskDto, ChatDetailDto, RemoteBridge, RemoteCommand, RemoteServerConfig,
    RemoteServerHandle, WorkspaceSnapshot,
};

fn seed_chat(bridge: &RemoteBridge) -> Result<(), Box<dyn std::error::Error>> {
    seed_chat_with_wakeup(bridge, false)
}

fn seed_chat_with_wakeup(
    bridge: &RemoteBridge,
    wakeup: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let task = |id: &str, can_stop: bool| BackgroundTaskDto {
        id: id.to_owned(),
        name: String::from("sleep 60"),
        kind: String::from("shell"),
        description: String::from("sleep 60"),
        label: String::from("Shell · sleep 60"),
        can_stop,
        state: crate::BackgroundTaskStateDto::Running,
    };
    let mut chat: ChatDetailDto = serde_json::from_value(json!({
        "summary": {
            "chat_id": "chat-1", "workspace_id": "ws-1", "provider": "claude",
            "provider_label": "Claude Code", "profile_label": "", "title": "Build",
            "run_state": "idle", "has_pending_permission": false, "has_pending_plan": false,
            "archived": false, "message_count": 0, "updated_at_secs": 0,
            "background_task_count": 2
        },
        "messages": [], "models": [], "config_options": [], "queued_prompts": [],
        "usage": creso_agents::UsageSnapshot::default()
    }))?;
    chat.background_tasks = vec![task("stoppable", true), task("fixed", false)];
    chat.summary.background_wakeup = wakeup.then(|| crate::BackgroundWakeupDto {
        at_secs: 1_000,
        reason: String::from("check CI"),
    });
    bridge.sync_workspaces(BTreeMap::from([(
        String::from("ws-1"),
        WorkspaceSnapshot {
            active_chats: vec![chat],
            ..WorkspaceSnapshot::default()
        },
    )]));
    Ok(())
}

fn stop_request(chat_id: &str, task_id: &str, token: Option<&str>) -> String {
    let auth = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    let body = json!({ "task_id": task_id }).to_string();
    format!(
        "POST /api/v1/workspaces/ws-1/chats/{chat_id}/background/stop HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[test]
fn stops_a_stoppable_task_and_rejects_the_rest() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    seed_chat(&bridge)?;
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
            status(http_request(addr, &stop_request("chat-1", "stoppable", None)).await?),
            Some(String::from("HTTP/1.1 401"))
        );
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let auth = Some(token.as_str());
        assert_eq!(
            status(http_request(addr, &stop_request("other", "stoppable", auth)).await?),
            Some(String::from("HTTP/1.1 404"))
        );
        assert_eq!(
            status(http_request(addr, &stop_request("chat-1", "ended", auth)).await?),
            Some(String::from("HTTP/1.1 404"))
        );
        assert_eq!(
            status(http_request(addr, &stop_request("chat-1", "fixed", auth)).await?),
            Some(String::from("HTTP/1.1 409"))
        );
        assert!(bridge.command_receiver().is_empty());
        assert_eq!(
            status(http_request(addr, &stop_request("chat-1", "stoppable", auth)).await?),
            Some(String::from("HTTP/1.1 202"))
        );
        assert_eq!(
            bridge.command_receiver().try_recv()?,
            RemoteCommand::StopBackgroundTask {
                workspace_id: String::from("ws-1"),
                chat_id: String::from("chat-1"),
                task_id: String::from("stoppable"),
            }
        );
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    handle.stop();
    Ok(())
}

fn cancel_wakeup_request(chat_id: &str, token: Option<&str>) -> String {
    let auth = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    format!(
        "POST /api/v1/workspaces/ws-1/chats/{chat_id}/wakeup/cancel HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

#[test]
fn cancels_a_pending_wakeup_only() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    seed_chat(&bridge)?;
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
            status(http_request(addr, &cancel_wakeup_request("chat-1", None)).await?),
            Some(String::from("HTTP/1.1 401"))
        );
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let auth = Some(token.as_str());
        assert_eq!(
            status(http_request(addr, &cancel_wakeup_request("other", auth)).await?),
            Some(String::from("HTTP/1.1 404"))
        );
        // No wake-up pending.
        assert_eq!(
            status(http_request(addr, &cancel_wakeup_request("chat-1", auth)).await?),
            Some(String::from("HTTP/1.1 404"))
        );
        assert!(bridge.command_receiver().is_empty());
        seed_chat_with_wakeup(&bridge, true)?;
        assert_eq!(
            status(http_request(addr, &cancel_wakeup_request("chat-1", auth)).await?),
            Some(String::from("HTTP/1.1 202"))
        );
        assert_eq!(
            bridge.command_receiver().try_recv()?,
            RemoteCommand::CancelWakeup {
                workspace_id: String::from("ws-1"),
                chat_id: String::from("chat-1"),
            }
        );
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    handle.stop();
    Ok(())
}
