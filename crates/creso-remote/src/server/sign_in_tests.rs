//! Which routes answer somebody who is not signed in, and what a phone may not do while remote
//! approvals are off.

use std::time::Duration;

use std::error::Error;

use super::test_support::{request, serve};
use super::tests::{http_request, pair_device};
use crate::RemoteCommand;

type TestResult = Result<(), Box<dyn Error>>;

/// Every route of the API that needs a paired device. The routines have their own list
/// (`routines/tests.rs`), and the sockets are checked where they are opened.
const ROUTES: [(&str, &str); 35] = [
    ("GET", "/me"),
    ("GET", "/themes"),
    ("GET", "/usage"),
    ("POST", "/usage/refresh"),
    ("GET", "/live/conversations"),
    ("DELETE", "/live/conversations/talk1"),
    ("GET", "/workspaces"),
    ("GET", "/workspaces/ws-1/git"),
    ("GET", "/workspaces/ws-1/routines"),
    ("GET", "/workspaces/ws-1/providers/codex/models"),
    ("POST", "/workspaces/ws-1/search"),
    ("GET", "/workspaces/ws-1/chats"),
    ("POST", "/workspaces/ws-1/chats"),
    ("GET", "/workspaces/ws-1/chats/chat-1"),
    ("POST", "/workspaces/ws-1/chats/chat-1/prompt"),
    ("PATCH", "/workspaces/ws-1/chats/chat-1/queue/1"),
    ("DELETE", "/workspaces/ws-1/chats/chat-1/queue/1"),
    ("POST", "/workspaces/ws-1/chats/chat-1/queue/1/send"),
    ("POST", "/workspaces/ws-1/chats/chat-1/queue/1/steer"),
    ("POST", "/workspaces/ws-1/chats/chat-1/scheduled"),
    ("POST", "/workspaces/ws-1/chats/chat-1/scheduled/1/send"),
    ("DELETE", "/workspaces/ws-1/chats/chat-1/scheduled/1"),
    ("POST", "/workspaces/ws-1/chats/chat-1/cancel"),
    ("POST", "/workspaces/ws-1/chats/chat-1/background/stop"),
    ("POST", "/workspaces/ws-1/chats/chat-1/wakeup/cancel"),
    ("POST", "/workspaces/ws-1/chats/chat-1/usage-limit/cancel"),
    ("POST", "/workspaces/ws-1/chats/chat-1/permission"),
    ("POST", "/workspaces/ws-1/chats/chat-1/plan"),
    ("POST", "/workspaces/ws-1/chats/chat-1/setup"),
    ("POST", "/workspaces/ws-1/chats/chat-1/config"),
    ("POST", "/workspaces/ws-1/chats/chat-1/restore"),
    ("POST", "/workspaces/ws-1/chats/chat-1/archive"),
    ("POST", "/workspaces/ws-1/chats/chat-1/mark"),
    ("POST", "/workspaces/ws-1/chats/chat-1/account"),
    ("POST", "/workspaces/ws-1/chats/chat-1/provider"),
];

#[test]
fn every_route_refuses_a_stranger() -> TestResult {
    serve(true, None, async |addr, bridge| {
        let unknown = "f".repeat(64);
        for (method, path) in ROUTES {
            let path = format!("/api/v1{path}");
            // The body is wrong as well: a stranger learns nothing about it.
            let body = (method != "GET").then_some("{}");
            for token in [None, Some(unknown.as_str())] {
                let answer = http_request(addr, &request(method, &path, token, body)).await?;
                assert!(
                    answer.starts_with("HTTP/1.1 401"),
                    "{method} {path}: {answer}"
                );
            }
        }
        assert!(bridge.command_receiver().is_empty());
        Ok(())
    })
}

#[test]
fn a_plan_is_answered_only_with_remote_approvals() -> TestResult {
    serve(false, None, async |addr, bridge| {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let answer = request(
            "POST",
            "/api/v1/workspaces/ws-1/chats/chat-1/plan",
            Some(&token),
            Some(r#"{"request_id":"req-1","accepted":false,"reason":"Too big"}"#),
        );
        let refused = http_request(addr, &answer).await?;
        assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
        assert!(bridge.command_receiver().is_empty());

        bridge.set_allow_approvals(true);
        for (outcome, status) in [
            (Ok(()), "202"),
            (Err(String::from("already answered")), "409"),
        ] {
            let commands = bridge.command_receiver();
            let desktop = async {
                let command =
                    tokio::time::timeout(Duration::from_secs(5), commands.recv()).await??;
                let RemoteCommand::RespondPlan {
                    workspace_id,
                    chat_id,
                    request_id,
                    accepted: false,
                    reason,
                    reply: Some(reply),
                } = command
                else {
                    return Err("expected the answer to the plan".into());
                };
                assert_eq!(
                    (workspace_id.as_str(), chat_id.as_str(), request_id.as_str()),
                    ("ws-1", "chat-1", "req-1")
                );
                assert_eq!(reason.as_deref(), Some("Too big"));
                reply.respond(outcome.clone());
                Ok::<(), Box<dyn std::error::Error>>(())
            };
            let (response, handled) = tokio::join!(http_request(addr, &answer), desktop);
            handled?;
            let response = response?;
            assert!(
                response.starts_with(&format!("HTTP/1.1 {status}")),
                "{response}"
            );
            if let Err(reason) = outcome {
                assert!(response.contains(&reason), "{response}");
            }
        }
        Ok(())
    })
}

/// The setup of the computer changes only while remote approvals are on.
#[test]
fn setup_changes_are_answered_only_with_remote_approvals() -> TestResult {
    serve(false, None, async |addr, bridge| {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let post = request(
            "POST",
            "/api/v1/workspaces/ws-1/chats/chat-1/setup",
            Some(&token),
            Some(r#"{"request_id":"setup-1","accepted":true,"checked":[0,2]}"#),
        );
        let refused = http_request(addr, &post).await?;
        assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
        assert!(bridge.command_receiver().is_empty());

        bridge.set_allow_approvals(true);
        let commands = bridge.command_receiver();
        let desktop = async {
            let command = tokio::time::timeout(Duration::from_secs(5), commands.recv()).await??;
            let RemoteCommand::RespondSetup {
                answer,
                reply: Some(reply),
                ..
            } = command
            else {
                return Err("expected the answer to the proposal".into());
            };
            assert_eq!(answer.request_id, "setup-1");
            assert!(answer.accepted);
            assert_eq!(answer.checked, [0, 2]);
            reply.respond(Err(String::from("already answered")));
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (response, handled) = tokio::join!(http_request(addr, &post), desktop);
        handled?;
        let response = response?;
        assert!(response.starts_with("HTTP/1.1 409"), "{response}");
        assert!(response.contains("already answered"), "{response}");
        Ok(())
    })
}
