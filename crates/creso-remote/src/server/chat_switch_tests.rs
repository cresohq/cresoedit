use std::error::Error;
use std::time::Duration;

use super::test_support::{request, serve};
use super::tests::{http_request, pair_device};
use crate::test_support::{empty_chat, show_chat};
use crate::{AccountSwitch, RemoteCommand};

fn post(chat: &str, path: &str, body: &str, token: &str) -> String {
    let path = format!("/api/v1/workspaces/ws-1/chats/{chat}/{path}");
    request("POST", &path, Some(token), Some(body))
}

#[test]
fn switches_reach_the_host_and_report_a_refusal() -> Result<(), Box<dyn Error>> {
    serve(false, None, async |addr, bridge| {
        show_chat(&bridge, empty_chat());
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let cases = [
            ("account", r#"{"profile_id":"work"}"#, Ok(()), "202"),
            ("account", r#"{"use_api_key":true}"#, Err("busy"), "409"),
            ("provider", r#"{"provider":"codex"}"#, Ok(()), "202"),
        ];
        for (path, body, result, status) in cases {
            let receiver = bridge.command_receiver();
            let host = async {
                let command =
                    tokio::time::timeout(Duration::from_secs(60), receiver.recv()).await??;
                let reply = match command {
                    RemoteCommand::SwitchChatAccount { switch, reply, .. } => {
                        assert!(matches!(
                            switch,
                            AccountSwitch::Profile(_) | AccountSwitch::ApiKey(true)
                        ));
                        reply
                    }
                    RemoteCommand::SwitchChatProvider {
                        provider, reply, ..
                    } => {
                        assert_eq!(provider, creso_agents::ProviderId::Codex);
                        reply
                    }
                    _ => return Err("Expected a switch command".into()),
                };
                reply.respond(result.map_err(String::from));
                Ok::<(), Box<dyn Error>>(())
            };
            let request = post("chat-1", path, body, &token);
            let (response, handled) = tokio::join!(http_request(addr, &request), host);
            handled?;
            let response = response?;
            assert!(
                response.starts_with(&format!("HTTP/1.1 {status}")),
                "{response}"
            );
            if let Err(message) = result {
                assert!(response.contains(message), "{response}");
            }
        }
        Ok(())
    })
}

#[test]
fn invalid_switches_never_reach_the_host() -> Result<(), Box<dyn Error>> {
    serve(false, None, async |addr, bridge| {
        show_chat(&bridge, empty_chat());
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let receiver = bridge.command_receiver();
        let cases = [
            ("chat-1", "account", "{}", "400"),
            (
                "chat-1",
                "account",
                r#"{"profile_id":"a","use_api_key":true}"#,
                "400",
            ),
            ("chat-1", "provider", r#"{"provider":"nope"}"#, "422"),
            ("missing", "account", r#"{"profile_id":"a"}"#, "404"),
            ("missing", "provider", r#"{"provider":"codex"}"#, "404"),
        ];
        for (chat, path, body, status) in cases {
            let response = http_request(addr, &post(chat, path, body, &token)).await?;
            assert!(
                response.starts_with(&format!("HTTP/1.1 {status}")),
                "{path} {body}: {response}"
            );
        }
        assert!(receiver.try_recv().is_err());
        Ok(())
    })
}
