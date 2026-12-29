use serde_json::json;

use crate::RemoteCommand;
use crate::server::test_support::{request, serve};
use crate::server::tests::{http_request, pair_device};
use crate::test_support::{empty_chat, show_chat};

fn rename_request(chat_id: &str, title: &str, token: Option<&str>) -> String {
    let path = format!("/api/v1/workspaces/ws-1/chats/{chat_id}/title");
    let body = json!({ "title": title }).to_string();
    request("POST", &path, token, Some(&body))
}

#[test]
fn a_paired_phone_renames_an_active_chat_but_not_to_nothing()
-> Result<(), Box<dyn std::error::Error>> {
    serve(false, None, async |addr, bridge| {
        show_chat(&bridge, empty_chat());
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let auth = Some(token.as_str());
        for (chat_id, title, token, status) in [
            ("chat-1", "Cart", None, "401"),
            ("gone", "Cart", auth, "404"),
            ("chat-1", " \n ", auth, "400"),
        ] {
            let refused = http_request(addr, &rename_request(chat_id, title, token)).await?;
            assert!(
                refused.starts_with(&format!("HTTP/1.1 {status}")),
                "{chat_id} {title:?}: {refused}"
            );
        }
        assert!(bridge.command_receiver().is_empty());
        let accepted = http_request(addr, &rename_request("chat-1", "Cart", auth)).await?;
        assert!(accepted.starts_with("HTTP/1.1 202"));
        assert_eq!(
            bridge.command_receiver().try_recv()?,
            RemoteCommand::RenameChat {
                workspace_id: String::from("ws-1"),
                chat_id: String::from("chat-1"),
                title: String::from("Cart"),
            }
        );
        Ok(())
    })
}
