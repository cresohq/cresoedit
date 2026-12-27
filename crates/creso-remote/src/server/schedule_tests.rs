use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::queue_tests::seed_scheduled;
use super::tests::{http_request, pair_device};
use crate::{
    RemoteBridge, RemoteCommand, RemoteServerConfig, RemoteServerHandle, SchedulePromptError,
    SchedulePromptRequest, ServerEvent,
};

fn schedule_request(chat_id: &str, body: &str, token: Option<&str>) -> String {
    let auth = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    format!(
        "POST /api/v1/workspaces/ws-1/chats/{chat_id}/scheduled HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn me_request(token: &str) -> String {
    format!(
        "GET /api/v1/me HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    )
}

fn in_ten_minutes() -> Result<u64, Box<dyn std::error::Error>> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() + 600)
}

fn start(bridge: &RemoteBridge) -> Result<RemoteServerHandle, Box<dyn std::error::Error>> {
    Ok(RemoteServerHandle::start(
        &RemoteServerConfig {
            bind_addr: String::from("127.0.0.1"),
            port: 0,
            public_url: None,
        },
        bridge.clone(),
    )?)
}

#[test]
fn planning_a_prompt_reports_the_hosts_result() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    seed_scheduled(&bridge, Vec::new());
    let handle = start(&bridge)?;
    let addr = handle.bound_addr();
    let send_at_secs = in_ten_minutes()?;
    let body = format!(r#"{{"text":"  Later  ","send_at_secs":{send_at_secs}}}"#);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let response = http_request(addr, &schedule_request("chat-1", &body, None)).await?;
        assert!(response.starts_with("HTTP/1.1 401"));
        let (_, token) = pair_device(addr, &bridge, "").await?;
        for (result, status) in [
            (Ok(()), "200"),
            (Err(SchedulePromptError::Missing), "404"),
            (Err(SchedulePromptError::Disabled), "403"),
        ] {
            let request = schedule_request("chat-1", &body, Some(&token));
            let receiver = bridge.command_receiver();
            let host = async {
                let RemoteCommand::SchedulePrompt {
                    workspace_id,
                    chat_id,
                    request,
                    reply,
                } = tokio::time::timeout(Duration::from_secs(2), receiver.recv()).await??
                else {
                    return Err("Expected a schedule command".into());
                };
                assert_eq!(
                    (workspace_id.as_str(), chat_id.as_str()),
                    ("ws-1", "chat-1")
                );
                assert_eq!(
                    request,
                    SchedulePromptRequest {
                        text: String::from("  Later  "),
                        send_at_secs,
                    }
                );
                reply.respond_with(|| result);
                Ok::<(), Box<dyn std::error::Error>>(())
            };
            let (response, handled) = tokio::join!(http_request(addr, &request), host);
            handled?;
            let response = response?;
            assert!(
                response.starts_with(&format!("HTTP/1.1 {status}")),
                "{response}"
            );
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    handle.stop();
    Ok(())
}

#[test]
fn planning_is_rejected_without_reaching_the_host() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    seed_scheduled(&bridge, Vec::new());
    let handle = start(&bridge)?;
    let addr = handle.bound_addr();
    let later = in_ten_minutes()?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let auth = Some(token.as_str());
        let valid = format!(r#"{{"text":"Later","send_at_secs":{later}}}"#);
        let cases = [
            (
                "chat-1",
                String::from(r#"{"text":"Past","send_at_secs":60}"#),
                "400",
            ),
            (
                "chat-1",
                format!(r#"{{"text":"   ","send_at_secs":{later}}}"#),
                "400",
            ),
            ("missing-chat", valid.clone(), "404"),
        ];
        for (chat, body, status) in cases {
            let response = http_request(addr, &schedule_request(chat, &body, auth)).await?;
            assert!(
                response.starts_with(&format!("HTTP/1.1 {status}")),
                "{response}"
            );
        }

        let mut events = bridge.subscribe_events();
        bridge.set_planned_messages_enabled(false);
        assert!(matches!(
            events.try_recv()?,
            ServerEvent::HostSettingsUpdated {
                allow_approvals: false,
                planned_messages: false,
                read_aloud: false,
            }
        ));
        let me = http_request(addr, &me_request(&token)).await?;
        assert!(me.contains(r#""planned_messages":false"#), "{me}");
        let response = http_request(addr, &schedule_request("chat-1", &valid, auth)).await?;
        assert!(response.starts_with("HTTP/1.1 403"), "{response}");
        assert!(response.contains("Planned messages are turned off"));
        assert!(bridge.command_receiver().is_empty());
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    handle.stop();
    Ok(())
}
