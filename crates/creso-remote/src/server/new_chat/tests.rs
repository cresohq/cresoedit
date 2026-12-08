use std::collections::BTreeMap;
use std::time::Duration;

use creso_agents::ProviderId;
use creso_pilot::PilotThinking;

use crate::server::tests::{http_request, pair_device};
use crate::{
    ModelOptionDto, ProviderModelsDto, RemoteBridge, RemoteCommand, RemoteServerConfig,
    RemoteServerHandle, ThinkingOptionDto, WorkspaceSnapshot,
};

fn models() -> ProviderModelsDto {
    let high = ThinkingOptionDto {
        option: String::from("reasoning_effort"),
        value: String::from("high"),
        label: String::from("High"),
    };
    ProviderModelsDto {
        provider: ProviderId::Codex,
        models: vec![ModelOptionDto {
            id: String::from("gpt-5"),
            label: String::from("GPT-5"),
            thinking: vec![high.clone()],
        }],
        default_thinking: vec![high],
        preferred_model: Some(String::from("gpt-5")),
        preferred_thinking: None,
        error: None,
    }
}

#[test]
fn new_chat_lists_models_and_starts_with_thinking() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
    bridge.sync_workspaces(BTreeMap::from([(
        String::from("ws"),
        WorkspaceSnapshot::default(),
    )]));
    let config = RemoteServerConfig {
        bind_addr: String::from("127.0.0.1"),
        port: 0,
        public_url: None,
    };
    let handle = RemoteServerHandle::start(&config, bridge.clone())?;
    let addr = handle.bound_addr();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let path = "/api/v1/workspaces/ws/providers/codex/models";
        let unauth = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        assert!(http_request(addr, &unauth).await?.starts_with("HTTP/1.1 401"));

        let (_, token) = pair_device(addr, &bridge, "").await?;
        let auth = format!("Host: localhost\r\nAuthorization: Bearer {token}\r\nConnection: close");
        let commands = bridge.command_receiver();
        let list = format!("GET {path} HTTP/1.1\r\n{auth}\r\n\r\n");
        let (response, handled) = tokio::join!(http_request(addr, &list), async {
            let command = tokio::time::timeout(Duration::from_secs(2), commands.recv()).await??;
            let RemoteCommand::ListProviderModels { workspace_id, provider, reply } = command else {
                return Err("Missing model list command".into());
            };
            assert_eq!((workspace_id.as_str(), provider), ("ws", ProviderId::Codex));
            reply.respond(models());
            Ok::<(), Box<dyn std::error::Error>>(())
        });
        handled?;
        let response = response?;
        assert!(response.starts_with("HTTP/1.1 200"));
        let (_, body) = response.split_once("\r\n\r\n").ok_or("missing HTTP body")?;
        assert_eq!(serde_json::from_str::<ProviderModelsDto>(body)?, models());

        let (response, handled) = tokio::join!(http_request(addr, &list), async {
            let command = tokio::time::timeout(Duration::from_secs(2), commands.recv()).await??;
            drop(command);
            Ok::<(), Box<dyn std::error::Error>>(())
        });
        handled?;
        assert!(response?.starts_with("HTTP/1.1 404"));

        let body = r#"{"provider":"codex","profile_id":null,"model_id":"gpt-5","initial_prompt":null,"thinking":{"option":"reasoning_effort","value":"high"}}"#;
        let create = format!(
            "POST /api/v1/workspaces/ws/chats HTTP/1.1\r\n{auth}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        assert!(http_request(addr, &create).await?.starts_with("HTTP/1.1 202"));
        let command = commands.try_recv()?;
        let RemoteCommand::CreateChat { thinking, model_id, .. } = command else {
            return Err("Missing create chat command".into());
        };
        assert_eq!(model_id.as_deref(), Some("gpt-5"));
        let expected = PilotThinking {
            option: String::from("reasoning_effort"),
            value: String::from("high"),
        };
        assert_eq!(thinking, Some(expected));
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    handle.stop();
    Ok(())
}
