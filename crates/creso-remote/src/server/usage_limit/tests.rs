use crate::server::test_support::{request, serve};
use crate::server::tests::{http_request, pair_device};
use crate::test_support::{empty_chat, show_chat};
use crate::{RemoteBridge, RemoteCommand, RemoteRunState};

fn seed_chat(bridge: &RemoteBridge, continue_at_secs: Option<u64>) {
    let mut chat = empty_chat();
    chat.summary.run_state = RemoteRunState::Error;
    chat.summary.last_error = Some(String::from("You've hit your usage limit."));
    chat.summary.usage_limit_continue_at_secs = continue_at_secs;
    show_chat(bridge, chat);
}

fn cancel_request(chat_id: &str, token: Option<&str>) -> String {
    let path = format!("/api/v1/workspaces/ws-1/chats/{chat_id}/usage-limit/cancel");
    request("POST", &path, token, None)
}

#[test]
fn cancels_waiting_usage_limit_continue_and_rejects_idle_chats()
-> Result<(), Box<dyn std::error::Error>> {
    serve(false, None, async |addr, bridge| {
        seed_chat(&bridge, Some(1_800_000_000));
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
        seed_chat(&bridge, None);
        assert_eq!(
            status(http_request(addr, &cancel_request("chat-1", auth)).await?),
            Some(String::from("HTTP/1.1 404"))
        );
        Ok(())
    })
}
