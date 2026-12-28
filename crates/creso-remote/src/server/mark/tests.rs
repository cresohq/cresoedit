use crate::RemoteCommand;
use crate::server::test_support::{request, serve};
use crate::server::tests::{http_request, pair_device};
use crate::test_support::{empty_chat, show_chat};

fn mark_request(chat_id: &str, marked: bool, token: Option<&str>) -> String {
    let path = format!("/api/v1/workspaces/ws-1/chats/{chat_id}/mark");
    let body = format!("{{\"marked\":{marked}}}");
    request("POST", &path, token, Some(&body))
}

#[test]
fn a_paired_phone_sets_and_clears_the_mark_of_an_active_chat()
-> Result<(), Box<dyn std::error::Error>> {
    serve(false, None, async |addr, bridge| {
        show_chat(&bridge, empty_chat());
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
        Ok(())
    })
}
