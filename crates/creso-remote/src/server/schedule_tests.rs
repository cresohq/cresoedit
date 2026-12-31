use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::test_support::{request, serve};
use super::tests::{http_request, pair_device};
use crate::test_support::{empty_chat, show_chat};
use crate::{
    PromptMentions, RemoteCommand, SchedulePromptError, SchedulePromptRequest, ServerEvent,
};

fn schedule_request(chat_id: &str, body: &str, token: Option<&str>) -> String {
    let path = format!("/api/v1/workspaces/ws-1/chats/{chat_id}/scheduled");
    request("POST", &path, token, Some(body))
}

fn in_ten_minutes() -> Result<u64, Box<dyn std::error::Error>> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() + 600)
}

#[test]
fn planning_a_prompt_reports_the_hosts_result() -> Result<(), Box<dyn std::error::Error>> {
    serve(false, None, async |addr, bridge| {
        show_chat(&bridge, empty_chat());
        let send_at_secs = in_ten_minutes()?;
        let body = format!(r#"{{"text":"  Later  ","send_at_secs":{send_at_secs}}}"#);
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
                } = tokio::time::timeout(Duration::from_secs(60), receiver.recv()).await??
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
                        mentions: PromptMentions::default(),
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
        Ok(())
    })
}

#[test]
fn planning_is_rejected_without_reaching_the_host() -> Result<(), Box<dyn std::error::Error>> {
    serve(false, None, async |addr, bridge| {
        show_chat(&bridge, empty_chat());
        let later = in_ten_minutes()?;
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
                file_mentions: true,
            }
        ));
        let me = http_request(addr, &request("GET", "/api/v1/me", Some(&token), None)).await?;
        assert!(me.contains(r#""planned_messages":false"#), "{me}");
        let response = http_request(addr, &schedule_request("chat-1", &valid, auth)).await?;
        assert!(response.starts_with("HTTP/1.1 403"), "{response}");
        assert!(response.contains("Planned messages are turned off"));
        assert!(bridge.command_receiver().is_empty());
        Ok(())
    })
}
