use creso_agents::{
    AgentEvent, PermissionOption, PermissionOptionKind, PermissionRequest, ToolCallInfo,
    ToolCallStatus,
};

use super::{CliSessionState, handle_event};

fn perm(id: &str, title: &str) -> PermissionRequest {
    PermissionRequest {
        request_id: String::from(id),
        title: String::from(title),
        detail: String::new(),
        tool_name: Some(String::from("run_command")),
        command: None,
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: vec![PermissionOption {
            option_id: String::from("allow"),
            label: String::from("Allow once"),
            kind: PermissionOptionKind::AllowOnce,
        }],
    }
}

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
            delta: String::from("Hello \x1b[32m"),
        },
        &mut out,
    )?;
    handle_event(
        &mut state,
        &AgentEvent::TextDelta {
            local_id: 1,
            delta: String::from("world\x1b[0m"),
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
fn queues_parallel_permissions_in_fifo_order() -> std::io::Result<()> {
    let mut state = CliSessionState::default();
    let mut out = Vec::new();
    handle_event(
        &mut state,
        &AgentEvent::PermissionRequested {
            local_id: 1,
            request: perm("p1", "First command"),
        },
        &mut out,
    )?;
    handle_event(
        &mut state,
        &AgentEvent::PermissionRequested {
            local_id: 1,
            request: perm("p2", "Second command"),
        },
        &mut out,
    )?;
    handle_event(
        &mut state,
        &AgentEvent::PermissionRequested {
            local_id: 1,
            request: perm("p2", "Second updated"),
        },
        &mut out,
    )?;
    assert_eq!(
        state
            .pending_permission
            .as_ref()
            .map(|r| r.request_id.as_str()),
        Some("p1")
    );
    assert_eq!(state.queued_permission_count(), 1);
    let rendered = String::from_utf8_lossy(&out);
    assert!(rendered.contains("First command"));
    assert!(rendered.contains("[permission queued]"));

    let first = state.pop_permission();
    assert_eq!(first.as_ref().map(|r| r.request_id.as_str()), Some("p1"));
    assert_eq!(
        state.pending_permission.as_ref().map(|r| r.title.as_str()),
        Some("Second updated")
    );
    Ok(())
}

#[test]
fn turn_completed_clears_stale_pending_prompts() -> std::io::Result<()> {
    let mut state = CliSessionState {
        turn_active: true,
        pending_plan_id: Some(String::from("plan-9")),
        ..CliSessionState::default()
    };
    state.enqueue_permission(perm("p1", "First"));
    state.enqueue_permission(perm("p2", "Second"));
    let mut out = Vec::new();

    handle_event(
        &mut state,
        &AgentEvent::TurnCompleted {
            local_id: 1,
            stop_reason: Some(String::from("end_turn")),
        },
        &mut out,
    )?;
    assert!(state.pending_permission.is_none());
    assert_eq!(state.queued_permission_count(), 0);
    assert!(state.pending_plan_id.is_none());
    assert!(String::from_utf8_lossy(&out).contains("pending prompt closed"));
    Ok(())
}

#[test]
fn skips_empty_tool_updates_and_prints_non_empty() -> std::io::Result<()> {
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
                call_id: String::from("t0"),
                name: String::from("   "),
                summary: String::new(),
                status: ToolCallStatus::Running,
                ..ToolCallInfo::default()
            },
        },
        &mut out,
    )?;
    assert_eq!(out, [] as [u8; 0]);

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
    assert_eq!(
        String::from_utf8_lossy(&out),
        "[tool:done] Read Cargo.toml\n"
    );
    Ok(())
}

#[test]
fn tracks_failure_on_start_error_and_nonzero_exit() -> std::io::Result<()> {
    let mut failed_start = CliSessionState::default();
    let mut out = Vec::new();
    handle_event(
        &mut failed_start,
        &AgentEvent::Error {
            local_id: 1,
            message: String::from("binary crashed"),
        },
        &mut out,
    )?;
    assert_eq!(failed_start.failure.as_deref(), Some("binary crashed"));

    let mut nonzero_exit = CliSessionState {
        connected: true,
        ..CliSessionState::default()
    };
    handle_event(
        &mut nonzero_exit,
        &AgentEvent::Exited {
            local_id: 1,
            exit_code: Some(127),
        },
        &mut out,
    )?;
    assert_eq!(
        nonzero_exit.failure.as_deref(),
        Some("agent exited with code 127")
    );

    let mut clean_exit = CliSessionState {
        connected: true,
        ..CliSessionState::default()
    };
    handle_event(
        &mut clean_exit,
        &AgentEvent::Exited {
            local_id: 1,
            exit_code: Some(0),
        },
        &mut out,
    )?;
    assert!(clean_exit.failure.is_none());
    Ok(())
}
