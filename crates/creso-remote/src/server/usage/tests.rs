use std::time::Duration;

use creso_agents::ProviderId;

use crate::server::tests::{http_request, pair_device};
use crate::{
    AccountUsageDto, AccountUsageResponse, RemoteBridge, RemoteCommand, RemoteServerConfig,
    RemoteServerHandle, UsageLimitDto,
};

fn accounts() -> AccountUsageResponse {
    AccountUsageResponse {
        accounts: vec![AccountUsageDto {
            provider: ProviderId::Codex,
            provider_label: String::from("Codex"),
            account_label: String::from("Work"),
            plan_label: Some(String::from("Pro")),
            limits: vec![UsageLimitDto {
                label: String::from("5h Window"),
                short_label: String::from("5h"),
                used_percent: 62.0,
                resets_at: Some(1_900_000_000),
            }],
            age_secs: Some(5),
            refreshing: true,
            problem: None,
        }],
    }
}

#[test]
fn usage_needs_a_paired_device_and_refresh_the_same_origin()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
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
        let get = "GET /api/v1/usage HTTP/1.1\r\nHost: localhost\r\nConnection: close";
        let refresh = "POST /api/v1/usage/refresh HTTP/1.1\r\nHost: localhost\r\n\
                       Content-Length: 0\r\nConnection: close";
        for request in [get, refresh] {
            let response = http_request(addr, &format!("{request}\r\n\r\n")).await?;
            assert!(response.starts_with("HTTP/1.1 401"), "{response}");
        }

        let (_, token) = pair_device(addr, &bridge, "").await?;
        let auth = format!("Authorization: Bearer {token}");
        let commands = bridge.command_receiver();
        let foreign = format!("{refresh}\r\n{auth}\r\nOrigin: http://evil.example\r\n\r\n");
        let response = http_request(addr, &foreign).await?;
        assert!(response.starts_with("HTTP/1.1 403"), "{response}");
        assert!(commands.is_empty());

        for (request, forced) in [(get, false), (refresh, true)] {
            let request = format!("{request}\r\n{auth}\r\n\r\n");
            let (response, handled) = tokio::join!(http_request(addr, &request), async {
                let command = tokio::time::timeout(Duration::from_secs(2), commands.recv());
                let RemoteCommand::ReadAccountUsage { force, reply } = command.await?? else {
                    return Err("Missing usage command".into());
                };
                assert_eq!(force, forced);
                reply.respond(accounts());
                Ok::<(), Box<dyn std::error::Error>>(())
            });
            handled?;
            let response = response?;
            assert!(response.starts_with("HTTP/1.1 200"), "{response}");
            let (_, body) = response.split_once("\r\n\r\n").ok_or("missing HTTP body")?;
            assert_eq!(
                serde_json::from_str::<AccountUsageResponse>(body)?,
                accounts()
            );
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    handle.stop();
    Ok(())
}
