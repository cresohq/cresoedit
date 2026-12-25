use std::collections::BTreeMap;
use std::time::Duration;

use creso_agents::{PromptQueue, ProviderId, UsageSnapshot};

use super::tests::{http_request, pair_device};
use crate::{
    ChatDetailDto, ChatSummaryDto, EditQueuedPromptRequest, QueuedPromptDto, QueuedPromptEditError,
    RemoteBridge, RemoteCommand, RemoteRunState, RemoteServerConfig, RemoteServerHandle,
    ScheduledPromptDto, WorkspaceSnapshot,
};

fn seed_queue(bridge: &RemoteBridge, queue: &PromptQueue, sending: Option<u64>, has_plan: bool) {
    seed_chat(
        bridge,
        QueuedPromptDto::from_queue(queue, sending),
        Vec::new(),
        has_plan,
        false,
    );
}

/// Seeds a chat whose CLI supports steering; `can_steer` is the host's verdict.
fn seed_steerable(
    bridge: &RemoteBridge,
    queue: &PromptQueue,
    sending: Option<u64>,
    has_plan: bool,
    can_steer: bool,
) {
    seed_chat(
        bridge,
        QueuedPromptDto::from_queue(queue, sending),
        Vec::new(),
        has_plan,
        can_steer,
    );
}

pub(super) fn seed_scheduled(bridge: &RemoteBridge, scheduled: Vec<ScheduledPromptDto>) {
    seed_chat(bridge, Vec::new(), scheduled, false, false);
}

fn seed_chat(
    bridge: &RemoteBridge,
    queue_items: Vec<QueuedPromptDto>,
    scheduled_items: Vec<ScheduledPromptDto>,
    has_plan: bool,
    can_steer: bool,
) {
    let chat = ChatDetailDto {
        summary: ChatSummaryDto {
            chat_id: String::from("chat-1"),
            workspace_id: String::from("ws-1"),
            provider: ProviderId::Codex,
            provider_label: String::from("Codex"),
            profile_label: String::new(),
            title: String::from("Test queue"),
            marked: false,
            selected_model: None,
            run_state: RemoteRunState::Working,
            has_pending_permission: false,
            has_pending_plan: has_plan,
            archived: false,
            message_count: 0,
            updated_at_secs: 0,
            last_error: None,
            background_task_count: 0,
            background_wakeup: None,
            usage_limit_continue_at_secs: None,
        },
        messages: Vec::new(),
        models: Vec::new(),
        config_options: Vec::new(),
        pending_permission: None,
        pending_plan: None,
        queued_prompts: queue_items.iter().map(|item| item.text.clone()).collect(),
        queue_items,
        scheduled_items,
        connecting_prompt_id: None,
        offers_steering: can_steer,
        can_steer,
        background_tasks: Vec::new(),
        supports_images: None,
        approval_mode: None,
        switch: None,
        usage: UsageSnapshot::default(),
        usage_limits: Vec::new(),
    };
    bridge.sync_workspaces(BTreeMap::from([(
        String::from("ws-1"),
        WorkspaceSnapshot {
            active_chats: vec![chat],
            ..WorkspaceSnapshot::default()
        },
    )]));
}

fn send_request(prompt_id: u64, token: Option<&str>) -> String {
    let auth = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    format!(
        "POST /api/v1/workspaces/ws-1/chats/chat-1/queue/{prompt_id}/send HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

#[test]
fn sends_the_selected_queued_prompt_and_rejects_unavailable_actions()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    let mut queue = PromptQueue::default();
    let first = queue.enqueue(String::from("Same text"), Vec::new());
    let selected = queue.enqueue(String::from("Same text"), Vec::new());
    seed_queue(&bridge, &queue, None, false);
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
        assert!(
            http_request(addr, &send_request(selected, None))
                .await?
                .starts_with("HTTP/1.1 401")
        );
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let auth = Some(token.as_str());
        assert!(
            http_request(addr, &send_request(selected + 1, auth))
                .await?
                .starts_with("HTTP/1.1 404")
        );
        assert!(
            http_request(addr, &send_request(selected, auth))
                .await?
                .starts_with("HTTP/1.1 202")
        );
        assert_eq!(
            bridge.command_receiver().try_recv()?,
            RemoteCommand::SendQueuedPromptNow {
                workspace_id: String::from("ws-1"),
                chat_id: String::from("chat-1"),
                prompt_id: selected,
                allow_plan_rejection: false,
            }
        );
        seed_queue(&bridge, &queue, Some(selected), false);
        assert!(
            http_request(addr, &send_request(first, auth))
                .await?
                .starts_with("HTTP/1.1 409")
        );
        seed_queue(&bridge, &queue, None, true);
        assert!(
            http_request(addr, &send_request(first, auth))
                .await?
                .starts_with("HTTP/1.1 403")
        );
        assert!(bridge.command_receiver().is_empty());
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    handle.stop();
    Ok(())
}

fn steer_request(prompt_id: u64, token: Option<&str>) -> String {
    let auth = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    format!(
        "POST /api/v1/workspaces/ws-1/chats/chat-1/queue/{prompt_id}/steer HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

#[test]
fn steers_the_selected_queued_prompt_only_when_the_host_allows_it()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    let mut queue = PromptQueue::default();
    let first = queue.enqueue(String::from("Same text"), Vec::new());
    let selected = queue.enqueue(String::from("Same text"), Vec::new());
    seed_steerable(&bridge, &queue, None, false, true);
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
            status(http_request(addr, &steer_request(selected, None)).await?),
            Some(String::from("HTTP/1.1 401"))
        );
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let auth = Some(token.as_str());
        assert_eq!(
            status(http_request(addr, &steer_request(selected + 1, auth)).await?),
            Some(String::from("HTTP/1.1 404"))
        );
        assert_eq!(
            status(http_request(addr, &steer_request(selected, auth)).await?),
            Some(String::from("HTTP/1.1 202"))
        );
        assert_eq!(
            bridge.command_receiver().try_recv()?,
            RemoteCommand::SteerQueuedPrompt {
                workspace_id: String::from("ws-1"),
                chat_id: String::from("chat-1"),
                prompt_id: selected,
            }
        );

        // The host says no (approval pending, "Send now" pending, rewinding, …).
        seed_steerable(&bridge, &queue, None, false, false);
        assert_eq!(
            status(http_request(addr, &steer_request(first, auth)).await?),
            Some(String::from("HTTP/1.1 409"))
        );
        // Another queued message is on its way out.
        seed_steerable(&bridge, &queue, Some(selected), false, true);
        assert_eq!(
            status(http_request(addr, &steer_request(first, auth)).await?),
            Some(String::from("HTTP/1.1 409"))
        );
        // A steer is a prompt: with a pending plan it follows the approval setting.
        seed_steerable(&bridge, &queue, None, true, true);
        assert_eq!(
            status(http_request(addr, &steer_request(first, auth)).await?),
            Some(String::from("HTTP/1.1 403"))
        );
        assert!(bridge.command_receiver().is_empty());
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    handle.stop();
    Ok(())
}

fn edit_request(prompt_id: u64, token: Option<&str>) -> String {
    let auth = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    let body = r#"{"original_text":"Original","text":"Updated"}"#;
    format!(
        "PATCH /api/v1/workspaces/ws-1/chats/chat-1/queue/{prompt_id} HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[test]
fn a_queued_edit_reports_the_hosts_result() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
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
        assert!(
            http_request(addr, &edit_request(2, None))
                .await?
                .starts_with("HTTP/1.1 401")
        );
        let (_, token) = pair_device(addr, &bridge, "").await?;
        for (result, status) in [
            (Ok(()), "200"),
            (Err(QueuedPromptEditError::Missing), "404"),
        ] {
            let request = edit_request(2, Some(&token));
            let receiver = bridge.command_receiver();
            let host = async {
                let RemoteCommand::EditQueuedPrompt {
                    workspace_id,
                    chat_id,
                    prompt_id,
                    edit,
                    reply,
                } = tokio::time::timeout(Duration::from_secs(2), receiver.recv()).await??
                else {
                    return Err("Expected a queued edit command".into());
                };
                assert_eq!(
                    (workspace_id.as_str(), chat_id.as_str(), prompt_id),
                    ("ws-1", "chat-1", 2)
                );
                assert_eq!(
                    edit,
                    EditQueuedPromptRequest {
                        original_text: String::from("Original"),
                        text: String::from("Updated")
                    }
                );
                reply.respond_with(|| result);
                Ok::<(), Box<dyn std::error::Error>>(())
            };
            let (response, handled) = tokio::join!(http_request(addr, &request), host);
            handled?;
            assert!(response?.starts_with(&format!("HTTP/1.1 {status}")));
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    handle.stop();
    Ok(())
}

fn scheduled_send_request(prompt_id: u64, token: Option<&str>) -> String {
    let auth = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    format!(
        "POST /api/v1/workspaces/ws-1/chats/chat-1/scheduled/{prompt_id}/send HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

fn scheduled_remove_request(prompt_id: u64, token: Option<&str>) -> String {
    let auth = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    format!(
        "DELETE /api/v1/workspaces/ws-1/chats/chat-1/scheduled/{prompt_id} HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

#[test]
fn sends_and_removes_scheduled_prompts() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    let item = ScheduledPromptDto {
        id: 9,
        text: String::from("Later"),
        attachment_count: 0,
        send_at_secs: 90,
    };
    seed_scheduled(&bridge, vec![item]);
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
        assert!(
            http_request(addr, &scheduled_send_request(9, None))
                .await?
                .starts_with("HTTP/1.1 401")
        );
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let auth = Some(token.as_str());
        assert!(
            http_request(addr, &scheduled_send_request(99, auth))
                .await?
                .starts_with("HTTP/1.1 404")
        );
        assert!(
            http_request(addr, &scheduled_send_request(9, auth))
                .await?
                .starts_with("HTTP/1.1 202")
        );
        assert_eq!(
            bridge.command_receiver().try_recv()?,
            RemoteCommand::SendScheduledPromptNow {
                workspace_id: String::from("ws-1"),
                chat_id: String::from("chat-1"),
                prompt_id: 9,
            }
        );
        assert!(
            http_request(addr, &scheduled_remove_request(9, auth))
                .await?
                .starts_with("HTTP/1.1 202")
        );
        assert_eq!(
            bridge.command_receiver().try_recv()?,
            RemoteCommand::RemoveScheduledPrompt {
                workspace_id: String::from("ws-1"),
                chat_id: String::from("chat-1"),
                prompt_id: 9,
            }
        );
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    handle.stop();
    Ok(())
}

fn remove_request(prompt_id: u64, token: Option<&str>) -> String {
    let auth = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    format!(
        "DELETE /api/v1/workspaces/ws-1/chats/chat-1/queue/{prompt_id} HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

#[test]
fn removing_a_queued_prompt_reports_the_hosts_result() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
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
        assert!(
            http_request(addr, &remove_request(4, None))
                .await?
                .starts_with("HTTP/1.1 401")
        );
        assert!(bridge.command_receiver().is_empty());
        let (_, token) = pair_device(addr, &bridge, "").await?;
        for (result, status, body) in [
            (Ok(()), "200", r#"{"ok":true}"#),
            (
                Err(QueuedPromptEditError::Missing),
                "404",
                "This message has already left the queue.",
            ),
            (
                Err(QueuedPromptEditError::Sending),
                "409",
                "This message is already being sent.",
            ),
        ] {
            let request = remove_request(4, Some(&token));
            let receiver = bridge.command_receiver();
            let host = async {
                let RemoteCommand::RemoveQueuedPrompt {
                    workspace_id,
                    chat_id,
                    prompt_id,
                    reply,
                } = tokio::time::timeout(Duration::from_secs(2), receiver.recv()).await??
                else {
                    return Err("Expected a queued removal command".into());
                };
                assert_eq!(
                    (workspace_id.as_str(), chat_id.as_str(), prompt_id),
                    ("ws-1", "chat-1", 4)
                );
                reply.respond_with(|| result);
                Ok::<(), Box<dyn std::error::Error>>(())
            };
            let (response, handled) = tokio::join!(http_request(addr, &request), host);
            handled?;
            let response = response?;
            assert!(response.starts_with(&format!("HTTP/1.1 {status}")));
            assert!(response.contains(body), "{response}");
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    handle.stop();
    Ok(())
}
