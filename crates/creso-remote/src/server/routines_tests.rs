use std::time::Duration;

use super::tests::{http_request, pair_device};
use crate::routines::{RoutineDto, RoutinesResponse};
use crate::{RemoteBridge, RemoteServerConfig, RemoteServerHandle, ServerEvent};

fn routines_request(token: Option<&str>) -> String {
    let auth = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    format!(
        "GET /api/v1/workspaces/ws-1/routines HTTP/1.1\r\nHost: localhost\r\n{auth}Connection: close\r\n\r\n"
    )
}

fn routine(name: &str) -> RoutineDto {
    RoutineDto {
        id: format!("id-{name}"),
        name: name.to_owned(),
        schedule: String::from("Every weekday at 08:00"),
        next_run_at: Some(1_800_000_000),
        paused: false,
        last_run: None,
        chat_ids: vec![String::from("chat-1")],
    }
}

fn body(response: &str) -> Result<&str, &'static str> {
    response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body)
        .ok_or("missing HTTP body separator")
}

#[test]
fn routines_are_listed_only_while_they_are_on() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    let handle = RemoteServerHandle::start(
        &RemoteServerConfig {
            bind_addr: String::from("127.0.0.1"),
            port: 0,
            public_url: None,
        },
        bridge.clone(),
    )?;
    let addr = handle.bound_addr();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let response = http_request(addr, &routines_request(None)).await?;
        assert!(response.starts_with("HTTP/1.1 401"));
        let (_, token) = pair_device(addr, &bridge, "").await?;

        // Routines off: nothing to list.
        let response = http_request(addr, &routines_request(Some(&token))).await?;
        assert!(response.starts_with("HTTP/1.1 404"), "{response}");

        bridge.sync_routines("ws-1", Some(vec![routine("Triage")]));
        let response = http_request(addr, &routines_request(Some(&token))).await?;
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        let parsed: RoutinesResponse = serde_json::from_str(body(&response)?)?;
        assert_eq!(parsed.routines, vec![routine("Triage")]);

        bridge.sync_routines("ws-1", None);
        let response = http_request(addr, &routines_request(Some(&token))).await?;
        assert!(response.starts_with("HTTP/1.1 404"), "{response}");
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    handle.stop();
    Ok(())
}

#[test]
fn changed_routines_are_broadcast_once() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), false);
    let mut events = bridge.subscribe_events();
    bridge.increment_clients();
    bridge.sync_routines("ws-1", Some(vec![routine("Triage")]));
    // The same list again sends nothing.
    bridge.sync_routines("ws-1", Some(vec![routine("Triage")]));
    bridge.sync_routines("ws-1", None);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let first = tokio::time::timeout(Duration::from_secs(1), events.recv()).await??;
        assert!(matches!(
            first,
            ServerEvent::RoutinesUpdated { routines: Some(ref list), .. } if list.len() == 1
        ));
        let second = tokio::time::timeout(Duration::from_secs(1), events.recv()).await??;
        assert!(matches!(
            second,
            ServerEvent::RoutinesUpdated { routines: None, .. }
        ));
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    assert_eq!(bridge.routines("ws-1"), None);
    Ok(())
}
