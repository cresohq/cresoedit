use std::collections::BTreeMap;
use std::error::Error;
use std::time::Duration;

use super::queue_tests::seed_scheduled;
use super::tests::{http_request, pair_device};
use crate::{
    RemoteBridge, RemoteCommand, RemoteServerConfig, RemoteServerHandle, SendPromptError,
    WorkspaceSnapshot,
};

/// A valid 1×1 RGBA PNG.
const PIXEL_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

fn post(path: &str, body: &str, token: Option<&str>) -> String {
    let auth = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    format!(
        "POST /api/v1/workspaces/ws-1/chats/chat-1/{path} HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn image_body(prompt: &str, images: &[&str]) -> String {
    let images: Vec<_> = images
        .iter()
        .map(|data| serde_json::json!({ "mime_type": "image/png", "data": data }))
        .collect();
    serde_json::json!({ "prompt": prompt, "images": images }).to_string()
}

/// Seeds chat `chat-1` in `ws-1` with the agent's image support.
fn seed(bridge: &RemoteBridge, supports_images: Option<bool>) -> Result<(), Box<dyn Error>> {
    seed_scheduled(bridge, Vec::new());
    let mut chat = bridge
        .active_chat_detail("ws-1", "chat-1")
        .ok_or("chat was not seeded")?;
    chat.supports_images = supports_images;
    bridge.sync_workspaces(BTreeMap::from([(
        String::from("ws-1"),
        WorkspaceSnapshot {
            active_chats: vec![chat],
            ..WorkspaceSnapshot::default()
        },
    )]));
    Ok(())
}

fn start(bridge: &RemoteBridge) -> Result<RemoteServerHandle, Box<dyn Error>> {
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
fn image_prompts_reach_the_host_and_report_its_result() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    seed(&bridge, None)?;
    let handle = start(&bridge)?;
    let addr = handle.bound_addr();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let body = image_body("", &[PIXEL_PNG]);
        for (result, status) in [
            (Ok(()), "202"),
            (Err(SendPromptError::ImagesUnsupported), "400"),
            (Err(SendPromptError::Failed(String::from("offline"))), "409"),
        ] {
            let receiver = bridge.command_receiver();
            let host = async {
                let RemoteCommand::SendPrompt {
                    prompt,
                    images,
                    reply: Some(reply),
                    ..
                } = tokio::time::timeout(Duration::from_secs(5), receiver.recv()).await??
                else {
                    return Err("Expected a prompt with a reply".into());
                };
                assert_eq!(prompt, "");
                assert_eq!(images.len(), 1);
                assert_eq!(
                    images.first().map(|i| i.mime_type.as_str()),
                    Some("image/png")
                );
                reply.respond(result);
                Ok::<(), Box<dyn Error>>(())
            };
            let request = post("prompt", &body, Some(&token));
            let (response, handled) = tokio::join!(http_request(addr, &request), host);
            handled?;
            let response = response?;
            assert!(
                response.starts_with(&format!("HTTP/1.1 {status}")),
                "{response}"
            );
        }
        Ok::<(), Box<dyn Error>>(())
    })?;
    handle.stop();
    Ok(())
}

#[test]
fn invalid_image_prompts_never_reach_the_host() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    seed(&bridge, None)?;
    let handle = start(&bridge)?;
    let addr = handle.bound_addr();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let one = image_body("", &[PIXEL_PNG]);
        let unauth = http_request(addr, &post("prompt", &one, None)).await?;
        assert!(unauth.starts_with("HTTP/1.1 401"), "{unauth}");
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let token = Some(token.as_str());
        let cases = [
            (String::from(r#"{"prompt":"  "}"#), "400", "Add a message"),
            (image_body("", &[PIXEL_PNG; 7]), "400", "at most 6"),
            (image_body("look", &[PIXEL_PNG, "AAAA"]), "400", "Image 2"),
        ];
        for (body, status, message) in cases {
            let response = http_request(addr, &post("prompt", &body, token)).await?;
            assert!(
                response.starts_with(&format!("HTTP/1.1 {status}")),
                "{response}"
            );
            assert!(response.contains(message), "{response}");
        }
        seed(&bridge, Some(false))?;
        let response = http_request(addr, &post("prompt", &one, token)).await?;
        assert!(response.starts_with("HTTP/1.1 400"), "{response}");
        assert!(response.contains("does not accept images"), "{response}");
        assert!(bridge.command_receiver().try_recv().is_err());

        // Only the prompt route takes bodies above Axum's 2 MiB default.
        let large = serde_json::json!({ "prompt": "a".repeat(3 * 1024 * 1024) }).to_string();
        let response = http_request(addr, &post("prompt", &large, token)).await?;
        assert!(response.starts_with("HTTP/1.1 202"), "{response}");
        Ok::<(), Box<dyn Error>>(())
    })?;
    handle.stop();
    Ok(())
}

#[test]
fn a_retried_prompt_reaches_the_host_once() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    seed(&bridge, None)?;
    let handle = start(&bridge)?;
    let addr = handle.bound_addr();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let token = Some(token.as_str());
        let receiver = bridge.command_receiver();
        let body = r#"{"prompt":"hello","request_id":"req-1"}"#;
        for _ in 0..2 {
            let response = http_request(addr, &post("prompt", body, token)).await?;
            assert!(response.starts_with("HTTP/1.1 202"), "{response}");
        }
        let first = receiver.try_recv()?;
        assert!(
            matches!(first, RemoteCommand::SendPrompt { ref prompt, .. } if prompt == "hello"),
            "{first:?}"
        );
        assert!(receiver.try_recv().is_err(), "the retry was sent again");

        // A new message with the same text has a new ID and is sent.
        let next = r#"{"prompt":"hello","request_id":"req-2"}"#;
        let response = http_request(addr, &post("prompt", next, token)).await?;
        assert!(response.starts_with("HTTP/1.1 202"), "{response}");
        assert!(receiver.try_recv().is_ok());
        Ok::<(), Box<dyn Error>>(())
    })?;
    handle.stop();
    Ok(())
}

#[test]
fn a_prompt_the_host_rejected_can_be_retried() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    seed(&bridge, None)?;
    let handle = start(&bridge)?;
    let addr = handle.bound_addr();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let (_, token) = pair_device(addr, &bridge, "").await?;
        let body = serde_json::json!({
            "prompt": "",
            "images": [{ "mime_type": "image/png", "data": PIXEL_PNG }],
            "request_id": "req-images",
        })
        .to_string();
        for (result, status) in [
            (Err(SendPromptError::Failed(String::from("offline"))), "409"),
            (Ok(()), "202"),
        ] {
            let receiver = bridge.command_receiver();
            let host = async {
                let RemoteCommand::SendPrompt {
                    reply: Some(reply), ..
                } = tokio::time::timeout(Duration::from_secs(5), receiver.recv()).await??
                else {
                    return Err("Expected a prompt with a reply".into());
                };
                reply.respond(result);
                Ok::<(), Box<dyn Error>>(())
            };
            let request = post("prompt", &body, Some(&token));
            let (response, handled) = tokio::join!(http_request(addr, &request), host);
            handled?;
            let response = response?;
            assert!(
                response.starts_with(&format!("HTTP/1.1 {status}")),
                "{response}"
            );
        }
        Ok::<(), Box<dyn Error>>(())
    })?;
    handle.stop();
    Ok(())
}
