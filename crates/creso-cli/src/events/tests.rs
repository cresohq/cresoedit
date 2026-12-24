use creso_agents::{
    AgentEvent, PermissionOption, PermissionOptionKind, PermissionRequest, ToolCallInfo,
    ToolCallStatus,
};

use super::{CliSessionState, handle_event};

#[test]
fn streams_text_and_finishes_on_turn_completed() -> std::io::Result<()> {
    let mut state = CliSessionState {
        turn_active: true,
        ..CliSessionState::default()
    };
    let mut out = Vec::new();
    handle_event(
        &mut state,
        &AgentEvent::TextDelta {
            local_id: 1,
            delta: String::from("Hello "),
        },
        &mut out,
    )?;
    handle_event(
        &mut state,
        &AgentEvent::TextDelta {
            local_id: 1,
            delta: String::from("world"),
        },
        &mut out,
    )?;
    handle_event(
        &mut state,
        &AgentEvent::TurnCompleted {
            local_id: 1,
            stop_reason: Some(String::from("end_turn")),
        },
        &mut out,
    )?;
    assert!(!state.turn_active);
    assert_eq!(state.stream, super::StreamKind::Idle);
    assert_eq!(String::from_utf8_lossy(&out), "Hello world\n");
    Ok(())
}

#[test]
fn surfaces_permission_request_without_approving() -> std::io::Result<()> {
    let mut state = CliSessionState::default();
    let mut out = Vec::new();
    let request = PermissionRequest {
        request_id: String::from("perm-42"),
        title: String::from("Edit main.rs"),
        detail: String::new(),
        tool_name: Some(String::from("edit_file")),
        command: None,
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: vec![PermissionOption {
            option_id: String::from("allow"),
            label: String::from("Allow once"),
            kind: PermissionOptionKind::AllowOnce,
        }],
    };
    handle_event(
        &mut state,
        &AgentEvent::PermissionRequested {
            local_id: 1,
            request: request.clone(),
        },
        &mut out,
    )?;
    assert_eq!(state.pending_permission, Some(request));
    assert!(String::from_utf8_lossy(&out).contains("Edit main.rs"));
    Ok(())
}

#[test]
fn prints_tool_and_exit_events() -> std::io::Result<()> {
    let mut state = CliSessionState {
        turn_active: true,
        ..CliSessionState::default()
    };
    let mut out = Vec::new();
    handle_event(
        &mut state,
        &AgentEvent::ToolCallUpdated {
            local_id: 1,
            tool_call: ToolCallInfo {
                call_id: String::from("t1"),
                name: String::from("read_file"),
                summary: String::from("Read Cargo.toml"),
                status: ToolCallStatus::Completed,
                ..ToolCallInfo::default()
            },
        },
        &mut out,
    )?;
    handle_event(
        &mut state,
        &AgentEvent::Exited {
            local_id: 1,
            exit_code: Some(0),
        },
        &mut out,
    )?;
    assert!(state.exited);
    assert!(!state.turn_active);
    let rendered = String::from_utf8_lossy(&out);
    assert!(rendered.contains("[tool:done] Read Cargo.toml"));
    assert!(rendered.contains("[exited] code=0"));
    Ok(())
}
