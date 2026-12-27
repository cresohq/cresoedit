//! Socket command parsing and dispatch.

use crate::pilot::PilotControl;
use crate::protocol::{RemoteCommand, ServerEvent};
use crate::state::RemoteBridge;

use super::{event_for_client, handle_ws_command, resync_event};

fn bridge() -> Result<(tempfile::TempDir, RemoteBridge), std::io::Error> {
    let dir = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
    Ok((dir, bridge))
}

#[test]
fn ping_is_answered_with_pong() -> Result<(), Box<dyn std::error::Error>> {
    let (_dir, bridge) = bridge()?;
    let reply = handle_ws_command(&bridge, &mut None, r#"{"type":"ping"}"#);
    assert!(matches!(reply, Some(ServerEvent::Pong)));
    assert_eq!(
        serde_json::to_string(&ServerEvent::Pong)?,
        r#"{"type":"pong"}"#
    );
    Ok(())
}

#[test]
fn resync_event_carries_the_workspace_list() -> Result<(), Box<dyn std::error::Error>> {
    let (_dir, bridge) = bridge()?;
    let event = resync_event(&bridge);
    let ServerEvent::Resync { workspaces, .. } = &event else {
        return Err("expected a resync event".into());
    };
    assert_eq!(workspaces.len(), bridge.list_workspaces().len());
    let json = serde_json::to_value(&event)?;
    assert_eq!(json.get("type").and_then(|t| t.as_str()), Some("resync"));
    assert!(
        json.get("workspaces")
            .is_some_and(serde_json::Value::is_array)
    );
    Ok(())
}

#[test]
fn invalid_payload_still_reports_an_error() -> Result<(), Box<dyn std::error::Error>> {
    let (_dir, bridge) = bridge()?;
    let reply = handle_ws_command(&bridge, &mut None, "not json");
    assert!(matches!(reply, Some(ServerEvent::CommandError { .. })));
    Ok(())
}

#[test]
fn rest_only_commands_are_rejected() -> Result<(), Box<dyn std::error::Error>> {
    let (_dir, bridge) = bridge()?;
    let commands = bridge.command_receiver();
    for raw in [
        r#"{"type":"send_prompt","workspace_id":"w","chat_id":"c","prompt":"hi"}"#,
        r#"{"type":"respond_permission","workspace_id":"w","chat_id":"c","request_id":"r","option_id":"o"}"#,
        r#"{"type":"archive_chat","workspace_id":"w","chat_id":"c"}"#,
    ] {
        let reply = handle_ws_command(&bridge, &mut None, raw);
        assert!(
            matches!(reply, Some(ServerEvent::CommandError { .. })),
            "{raw}"
        );
    }
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn socket_commands_reach_cresoedit() -> Result<(), Box<dyn std::error::Error>> {
    let (_dir, bridge) = bridge()?;
    let commands = bridge.command_receiver();
    let git = handle_ws_command(
        &bridge,
        &mut None,
        r#"{"type":"refresh_git","workspace_id":"w"}"#,
    );
    assert!(git.is_none());
    let workspace_id = String::from("w");
    assert_eq!(
        commands.try_recv()?,
        RemoteCommand::RefreshGit { workspace_id }
    );
    let raw = r#"{"type":"pilot_control","workspace_id":"w","action":"pause"}"#;
    assert!(handle_ws_command(&bridge, &mut None, raw).is_none());
    let expected = RemoteCommand::PilotControl {
        workspace_id: String::from("w"),
        action: PilotControl::Pause,
    };
    assert_eq!(commands.try_recv()?, expected);
    let raw = r#"{"type":"pilot_control","workspace_id":"w","action":"refresh"}"#;
    assert!(handle_ws_command(&bridge, &mut None, raw).is_none());
    let expected = RemoteCommand::PilotControl {
        workspace_id: String::from("w"),
        action: PilotControl::Refresh,
    };
    assert_eq!(commands.try_recv()?, expected);
    // The Stop button of one running issue.
    let raw = r#"{"type":"pilot_control","workspace_id":"w","action":{"stop_issue":{"issue":5}}}"#;
    assert!(handle_ws_command(&bridge, &mut None, raw).is_none());
    let expected = RemoteCommand::PilotControl {
        workspace_id: String::from("w"),
        action: PilotControl::StopIssue { issue: 5 },
    };
    assert_eq!(commands.try_recv()?, expected);
    // An action this desktop does not know is rejected without running anything.
    let raw = r#"{"type":"pilot_control","workspace_id":"w","action":"rewind"}"#;
    assert!(matches!(
        handle_ws_command(&bridge, &mut None, raw),
        Some(ServerEvent::CommandError { .. })
    ));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn unchanged_lists_are_left_out_for_clients_that_know_it() -> Result<(), Box<dyn std::error::Error>>
{
    let event = |only_active_changed| ServerEvent::WorkspaceChatsChanged {
        workspace_id: String::from("w"),
        active: Vec::new(),
        archived: Some(Vec::new()),
        providers: Some(Vec::new()),
        only_active_changed,
    };
    for (only_active, chat_deltas, keeps_lists) in [
        (true, true, false),
        (false, true, true),
        (true, false, true),
    ] {
        let sent = event_for_client(event(only_active), chat_deltas).ok_or("not sent")?;
        let json = serde_json::to_value(&sent)?;
        assert_eq!(json.get("archived").is_some(), keeps_lists);
        assert_eq!(json.get("providers").is_some(), keeps_lists);
        assert!(json.get("active").is_some());
    }
    Ok(())
}
