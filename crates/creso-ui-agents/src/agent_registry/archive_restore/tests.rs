use crate::context::Clock;
use std::path::PathBuf;
use std::time::Instant;

use creso_agents::{
    AgentEvent, AgentPlan, AgentRunState, ApprovalMode, PermissionOption, PermissionOptionKind,
    PermissionRequest, PlanDecision, ProviderId,
};

use super::{
    CLI_NOT_INSTALLED, RestorePrompt, RestoreStep, answer_permission, answer_plan, is_cli_missing,
    restore_prompt, step_restore,
};
use crate::agent_panel::AgentSessionState;

const ID: u64 = 7;

#[test]
fn a_missing_cli_is_told_apart_from_other_errors() {
    let err = CLI_NOT_INSTALLED.format(&[("provider", &ProviderId::Codex.display_name())]);
    assert!(is_cli_missing(&err), "{err}");
    assert!(!is_cli_missing("Restoring timed out"));
}

fn restoring_session() -> AgentSessionState {
    let mut session = AgentSessionState::new(
        ID,
        "claude-1".into(),
        PathBuf::from("/workspace"),
        ProviderId::Claude,
        None,
        None,
        "Archived chat".into(),
    );
    session.run_state = AgentRunState::Connecting;
    session
}

fn permission(request_id: &str) -> PermissionRequest {
    PermissionRequest {
        request_id: request_id.into(),
        title: "Run tests".into(),
        detail: String::new(),
        tool_name: None,
        command: Some("cargo test".into()),
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: vec![
            PermissionOption {
                option_id: "allow".into(),
                label: "Allow".into(),
                kind: PermissionOptionKind::AllowOnce,
            },
            PermissionOption {
                option_id: "reject".into(),
                label: "Reject".into(),
                kind: PermissionOptionKind::RejectOnce,
            },
        ],
    }
}

fn step(session: &mut AgentSessionState, event: AgentEvent, mode: ApprovalMode) -> RestoreStep {
    step_restore(
        session,
        event,
        mode,
        &PathBuf::from("/workspace"),
        Clock::system(),
    )
}

fn asked(request_id: &str) -> AgentEvent {
    AgentEvent::PermissionRequested {
        local_id: ID,
        request: permission(request_id),
    }
}

fn connected() -> AgentEvent {
    AgentEvent::Connected {
        local_id: ID,
        remote_session_id: "remote".into(),
        models: Vec::new(),
        config_options: Vec::new(),
        account_label: None,
        supports_images: false,
        supports_steering: false,
        resume_failed: None,
    }
}

#[test]
fn request_is_shown_then_answered_then_the_load_finishes() {
    let mut session = restoring_session();
    assert_eq!(restore_prompt(&session), None);

    let shown = step(&mut session, asked("r1"), ApprovalMode::Ask);
    assert_eq!(
        shown,
        RestoreStep::Loading {
            prompt_changed: true,
            auto_answer: None
        }
    );
    let request = permission("r1");
    assert_eq!(
        restore_prompt(&session),
        Some(RestorePrompt::Permission(&request))
    );

    assert!(!answer_permission(&mut session, "other"));
    assert!(answer_permission(&mut session, "r1"));
    assert_eq!(restore_prompt(&session), None);
    assert_eq!(session.run_state, AgentRunState::Connecting);

    assert_eq!(
        step(&mut session, connected(), ApprovalMode::Ask),
        RestoreStep::Connected
    );
}

#[test]
fn events_that_do_not_touch_the_request_do_not_report_a_change() {
    let mut session = restoring_session();
    step(&mut session, asked("r1"), ApprovalMode::Ask);
    let title = AgentEvent::TextDelta {
        local_id: ID,
        delta: "Replayed".into(),
    };
    assert_eq!(
        step(&mut session, title, ApprovalMode::Ask),
        RestoreStep::Loading {
            prompt_changed: false,
            auto_answer: None
        }
    );
    assert!(restore_prompt(&session).is_some());
}

#[test]
fn agent_exit_with_an_open_request_fails_the_restore() {
    let mut session = restoring_session();
    step(&mut session, asked("r1"), ApprovalMode::Ask);
    let error = AgentEvent::Error {
        local_id: ID,
        message: "Claude exited with code 3 while opening the chat: boom".into(),
    };
    assert_eq!(
        step(&mut session, error, ApprovalMode::Ask),
        RestoreStep::Failed("Claude exited with code 3 while opening the chat: boom".into())
    );
    let exited = AgentEvent::Exited {
        local_id: ID,
        exit_code: Some(3),
    };
    assert_eq!(
        step(&mut session, exited, ApprovalMode::Ask),
        RestoreStep::Failed("Agent exited with code 3 before restoring the chat.".into())
    );
}

#[test]
fn full_auto_answers_the_request_without_showing_it() {
    let mut session = restoring_session();
    assert_eq!(
        step(&mut session, asked("r1"), ApprovalMode::AutoApprove),
        RestoreStep::Loading {
            prompt_changed: false,
            auto_answer: Some(("r1".into(), "allow".into())),
        }
    );
    assert_eq!(restore_prompt(&session), None);
}

#[test]
fn plan_request_is_shown_and_answered() {
    let mut session = restoring_session();
    let plan = AgentPlan {
        request_id: "plan".into(),
        tool_call_id: "plan-call".into(),
        name: Some("Refactor".into()),
        overview: None,
        plan_markdown: "Run tests".into(),
        todos: Vec::new(),
        phases: Vec::new(),
        decision: PlanDecision::Pending,
    };
    let requested = AgentEvent::PlanRequested {
        local_id: ID,
        plan: plan.clone(),
    };
    assert!(matches!(
        step(&mut session, requested, ApprovalMode::Ask),
        RestoreStep::Loading {
            prompt_changed: true,
            ..
        }
    ));
    assert_eq!(restore_prompt(&session), Some(RestorePrompt::Plan(&plan)));
    assert_eq!(
        answer_plan(&mut session, false, Instant::now()),
        Some("plan".into())
    );
    assert_eq!(restore_prompt(&session), None);
    assert_eq!(session.run_state, AgentRunState::Connecting);
    assert_eq!(answer_plan(&mut session, true, Instant::now()), None);
}
