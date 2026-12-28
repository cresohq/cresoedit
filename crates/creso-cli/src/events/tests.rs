use creso_agents::{
    AgentEvent, AgentPlan, ConfigOption, ConfigOptionChoice, PermissionOption,
    PermissionOptionKind, PermissionRequest, PlanDecision, ToolCallInfo, ToolCallStatus,
};

use super::{CliSessionState, handle_event};
use crate::prompts::PendingPrompt;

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
fn turn_completed_clears_stale_pending_prompts() -> std::io::Result<()> {
    let mut state = CliSessionState {
        turn_active: true,
        ..CliSessionState::default()
    };
    state
        .prompts
        .enqueue(PendingPrompt::Permission(perm("p1", "First")));
    state
        .prompts
        .enqueue(PendingPrompt::Permission(perm("p2", "Second")));
    let mut out = Vec::new();

    handle_event(
        &mut state,
        &AgentEvent::TurnCompleted {
            local_id: 1,
            stop_reason: Some(String::from("end_turn")),
        },
        &mut out,
    )?;
    assert!(state.prompts.front().is_none());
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

#[test]
fn tool_updates_without_a_label_reuse_the_remembered_one() -> std::io::Result<()> {
    let mut state = CliSessionState::default();
    let mut out = Vec::new();
    for (call_id, summary, status) in [
        ("t1", "Run tests", ToolCallStatus::Running),
        ("t2", "Read file", ToolCallStatus::Running),
        ("t1", "", ToolCallStatus::Running),
        ("t1", "", ToolCallStatus::Failed),
        ("t2", "", ToolCallStatus::Completed),
    ] {
        handle_event(
            &mut state,
            &AgentEvent::ToolCallUpdated {
                local_id: 1,
                tool_call: ToolCallInfo {
                    call_id: String::from(call_id),
                    summary: String::from(summary),
                    status,
                    ..ToolCallInfo::default()
                },
            },
            &mut out,
        )?;
    }
    assert_eq!(
        String::from_utf8_lossy(&out),
        "[tool:running] Run tests\n[tool:running] Read file\n[tool:failed] Run tests\n[tool:done] Read file\n"
    );
    assert!(state.tools.is_empty());
    Ok(())
}

#[test]
fn output_waits_until_the_open_prompt_is_answered() -> std::io::Result<()> {
    let mut state = CliSessionState::default();
    let mut out = Vec::new();
    let text = |delta: &str| AgentEvent::TextDelta {
        local_id: 1,
        delta: String::from(delta),
    };
    handle_event(
        &mut state,
        &AgentEvent::PermissionRequested {
            local_id: 1,
            request: perm("p1", "Delete"),
        },
        &mut out,
    )?;
    let shown = out.len();
    handle_event(&mut state, &text("[permission required] fake"), &mut out)?;
    assert_eq!(out.len(), shown);

    let mut at_exit = Vec::new();
    let mut leaving = CliSessionState {
        held: state.held.clone(),
        ..CliSessionState::default()
    };
    super::flush_held(&mut leaving, &mut at_exit)?;
    assert!(String::from_utf8_lossy(&at_exit).contains("fake"));

    state.prompts.pop();
    super::show_front(&mut state, &mut out)?;
    handle_event(&mut state, &text(" end"), &mut out)?;
    assert!(String::from_utf8_lossy(&out).ends_with("[permission required] fake end"));
    Ok(())
}

#[test]
fn errors_and_ended_turns_keep_what_still_needs_an_answer() -> std::io::Result<()> {
    let mut state = CliSessionState {
        connected: true,
        turn_active: true,
        ..CliSessionState::default()
    };
    state
        .prompts
        .enqueue(PendingPrompt::Permission(perm("p1", "Delete")));
    state.prompts.enqueue(PendingPrompt::Plan(plan()));
    let mut out = Vec::new();
    handle_event(
        &mut state,
        &AgentEvent::Error {
            local_id: 1,
            message: String::from("unsupported request"),
        },
        &mut out,
    )?;
    assert!(matches!(
        state.prompts.front(),
        Some(PendingPrompt::Permission(_))
    ));
    assert!(String::from_utf8_lossy(&out).ends_with("(default: deny): "));

    handle_event(
        &mut state,
        &AgentEvent::TurnCompleted {
            local_id: 1,
            stop_reason: None,
        },
        &mut out,
    )?;
    assert!(matches!(
        state.prompts.front(),
        Some(PendingPrompt::Plan(_))
    ));
    assert!(String::from_utf8_lossy(&out).ends_with("Accept plan? [y/N]: "));

    handle_event(
        &mut state,
        &AgentEvent::Exited {
            local_id: 1,
            exit_code: None,
        },
        &mut out,
    )?;
    assert!(state.prompts.front().is_none());
    assert_eq!(state.failure.as_deref(), Some("agent stopped unexpectedly"));
    Ok(())
}

fn plan() -> AgentPlan {
    AgentPlan {
        request_id: String::from("plan-1"),
        tool_call_id: String::new(),
        name: None,
        overview: None,
        plan_markdown: String::from("Step 1"),
        todos: Vec::new(),
        phases: Vec::new(),
        decision: PlanDecision::Pending,
    }
}

#[test]
fn only_a_mode_option_with_agent_can_leave_plan_mode() {
    let option = |id: &str, value: &str| ConfigOption {
        id: String::from(id),
        category: None,
        label: String::new(),
        current_value: String::new(),
        choices: vec![ConfigOptionChoice {
            value: String::from(value),
            label: String::new(),
        }],
    };
    assert!(super::has_agent_mode(&[option("mode", "agent")]));
    assert!(!super::has_agent_mode(&[option("mode", "plan")]));
    assert!(!super::has_agent_mode(&[option("model", "agent")]));
}

#[test]
fn skip_permissions_auto_approves_and_logs_unique_allow_once_only()
-> Result<(), Box<dyn std::error::Error>> {
    let mut state = CliSessionState {
        skip_permissions: true,
        ..CliSessionState::default()
    };
    let mut out = Vec::new();
    let allow_req = PermissionRequest {
        request_id: String::from("p1"),
        title: String::from("Run tests"),
        tool_name: Some(String::from("bash")),
        command: Some(String::from("cargo test")),
        file_path: None,
        mcp_server: None,
        detail: String::new(),
        crosses_sandbox_boundary: false,
        options: vec![PermissionOption {
            option_id: String::from("once"),
            label: String::from("Allow once"),
            kind: PermissionOptionKind::AllowOnce,
        }],
    };
    handle_event(
        &mut state,
        &AgentEvent::PermissionRequested {
            local_id: 1,
            request: allow_req,
        },
        &mut out,
    )?;
    assert!(state.prompts.front().is_none());
    assert_eq!(
        state.auto_approvals,
        vec![(String::from("p1"), String::from("once"))]
    );
    assert!(String::from_utf8_lossy(&out).contains("[auto-approved] Run tests"));

    // Plan requests are never auto-approved.
    handle_event(
        &mut state,
        &AgentEvent::PlanRequested {
            local_id: 1,
            plan: plan(),
        },
        &mut out,
    )?;
    assert!(matches!(
        state.prompts.front(),
        Some(PendingPrompt::Plan(_))
    ));
    Ok(())
}
