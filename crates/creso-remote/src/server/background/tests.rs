use serde_json::json;

use crate::server::test_support::{request, serve};
use crate::server::tests::{http_request, pair_device};
use crate::test_support::{empty_chat, show_chat};
use crate::{BackgroundTaskDto, RemoteBridge, RemoteCommand};

fn seed_chat(bridge: &RemoteBridge, wakeup: bool) {
    let task = |id: &str, can_stop: bool| BackgroundTaskDto {
        id: id.to_owned(),
        name: String::from("sleep 60"),
        kind: String::from("shell"),
        description: String::from("sleep 60"),
        label: String::from("Shell · sleep 60"),
        can_stop,
        state: crate::BackgroundTaskStateDto::Running,
    };
    let mut chat = empty_chat();
    chat.background_tasks = vec![task("stoppable", true), task("fixed", false)];
    chat.summary.background_task_count = 2;
    chat.summary.background_wakeup = wakeup.then(|| crate::BackgroundWakeupDto {
        at_secs: 1_000,
        reason: String::from("check CI"),
    });
    show_chat(bridge, chat);
}

fn stop_request(chat_id: &str, task_id: &str, token: Option<&str>) -> String {
    let path = format!("/api/v1/workspaces/ws-1/chats/{chat_id}/background/stop");
    let body = json!({ "task_id": task_id }).to_string();
    request("POST", &path, token, Some(&body))
}

#[test]
fn stops_a_stoppable_task_and_rejects_the_rest() -> Result<(), Box<dyn std::error::Error>> {
    serve(false, None, async |addr, bridge| {
        seed_chat(&bridge, false);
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
        Ok(())
    })
}

fn cancel_wakeup_request(chat_id: &str, token: Option<&str>) -> String {
    let path = format!("/api/v1/workspaces/ws-1/chats/{chat_id}/wakeup/cancel");
    request("POST", &path, token, None)
}

#[test]
fn cancels_a_pending_wakeup_only() -> Result<(), Box<dyn std::error::Error>> {
    serve(false, None, async |addr, bridge| {
        seed_chat(&bridge, false);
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
        seed_chat(&bridge, true);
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
        Ok(())
    })
}
