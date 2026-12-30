mod builtin_mcp;
mod completion;
mod permissions;
mod suggestions;

use std::path::PathBuf;
use std::time::Duration;

use creso_agents::{ConfigOption, PermissionOption, PlanTodoStatus, ProviderId, ToolCallStatus};

use super::*;

const SESSION_ID: LocalSessionId = 1;

fn session() -> AgentSessionState {
    AgentSessionState::new(
        SESSION_ID,
        "chat".into(),
        PathBuf::from("/workspace"),
        ProviderId::Cursor,
        None,
        None,
        "New chat".into(),
    )
}

fn apply(session: &mut AgentSessionState, event: AgentEvent) -> Effect {
    reduce_agent_event(
        Some(session),
        event,
        ApprovalMode::Ask,
        None,
        Clock::system(),
    )
}

fn text_delta(text: &str) -> AgentEvent {
    AgentEvent::TextDelta {
        local_id: SESSION_ID,
        delta: text.into(),
    }
}

fn pending_plan() -> AgentPlan {
    AgentPlan {
        request_id: "plan".into(),
        tool_call_id: "plan-call".into(),
        name: Some("Refactor".into()),
        overview: None,
        plan_markdown: "Run tests".into(),
        todos: Vec::new(),
        phases: Vec::new(),
        decision: PlanDecision::Pending,
    }
}

fn todo(id: &str, content: &str, status: PlanTodoStatus) -> PlanTodo {
    PlanTodo {
        id: id.into(),
        content: content.into(),
        status,
    }
}

#[test]
fn handshake_selects_model_and_only_accepts_titles_for_the_connected_thread() {
    let mut session = session();
    session.account_label = Some("Cached account".into());
    let event = AgentEvent::Connected {
        local_id: SESSION_ID,
        remote_session_id: "thread".into(),
        models: Vec::new(),
        config_options: vec![ConfigOption {
            id: "model".into(),
            category: None,
            label: "Model".into(),
            current_value: "selected".into(),
            choices: Vec::new(),
        }],
        account_label: None,
        supports_images: true,
        supports_steering: true,
        resume_failed: None,
    };
    assert_eq!(event_session_id(&event), SESSION_ID);
    assert!(matches!(apply(&mut session, event), Effect::Connected));
    assert_eq!(session.run_state, AgentRunState::Idle);
    assert_eq!(session.turn_started_at, None);
    assert_eq!(session.selected_model.as_deref(), Some("selected"));
    assert_eq!(session.account_label.as_deref(), Some("Cached account"));
    assert_eq!(session.supports_images, Some(true));
    assert!(session.supports_steering);

    let title = |id: &str, title: &str| AgentEvent::TitleUpdated {
        local_id: SESSION_ID,
        remote_session_id: id.into(),
        title: title.into(),
    };
    assert!(matches!(
        apply(&mut session, title("old-thread", "Stale")),
        Effect::None
    ));
    assert_eq!(session.title, "New chat");
    assert!(matches!(
        apply(&mut session, title("thread", "Current")),
        Effect::TitleChanged
    ));
    assert!(matches!(
        apply(&mut session, title("thread", "Current")),
        Effect::None
    ));
    assert_eq!(session.title, "Current");

    session.title_locked = true;
    assert!(matches!(
        apply(&mut session, title("thread", "Ignored")),
        Effect::None
    ));
    assert_eq!(session.title, "Current");

    session.title_locked = false;
    let long = "n".repeat(creso_agents::MAX_CHAT_TITLE_CHARS + 50);
    assert!(matches!(
        apply(&mut session, title("thread", &long)),
        Effect::TitleChanged
    ));
    assert_eq!(
        session.title,
        "n".repeat(creso_agents::MAX_CHAT_TITLE_CHARS)
    );
}

#[test]
fn deltas_share_a_stream_and_break_paragraphs_after_thinking() {
    let mut session = session();
    session.push_message(ChatMessageRole::User, "Prompt".into(), Vec::new(), false);
    let thinking = || AgentEvent::ThinkingDelta {
        local_id: SESSION_ID,
        delta: "Thought.".into(),
    };

    assert!(matches!(
        apply(&mut session, text_delta("First")),
        Effect::None
    ));
    apply(&mut session, thinking());
    apply(&mut session, text_delta(", still first."));
    apply(&mut session, thinking());
    apply(&mut session, text_delta("Next paragraph."));
    assert_eq!(session.messages.len(), 2);
    let reply = session.messages.last();
    assert_eq!(
        reply.map(|message| message.text.as_str()),
        Some("First, still first.\n\nNext paragraph.")
    );
    assert_eq!(
        reply.map(|message| message.thinking.as_str()),
        Some("Thought.Thought.")
    );
    assert_eq!(session.run_state, AgentRunState::Working);
}

#[test]
fn partial_tool_updates_keep_titles_output_and_unique_paths() {
    let mut session = session();
    let tool_event = |tool_call| AgentEvent::ToolCallUpdated {
        local_id: SESSION_ID,
        tool_call,
    };
    let initial = ToolCallInfo {
        call_id: "tool".into(),
        name: "read_file".into(),
        summary: "Read main.rs".into(),
        output: Some("contents".into()),
        status: ToolCallStatus::Running,
        touched_files: vec![PathBuf::from("main.rs")],
        subagent: None,
        parent_call_id: None,
        mcp: None,
    };
    assert!(matches!(
        apply(&mut session, tool_event(initial.clone())),
        Effect::None
    ));
    apply(
        &mut session,
        tool_event(ToolCallInfo {
            name: String::new(),
            summary: String::new(),
            output: None,
            status: ToolCallStatus::Completed,
            touched_files: vec![PathBuf::from("main.rs"), PathBuf::from("lib.rs")],
            ..initial.clone()
        }),
    );
    let mut expected = initial;
    expected.status = ToolCallStatus::Completed;
    expected.touched_files.push(PathBuf::from("lib.rs"));
    let tools = session
        .messages
        .last()
        .map(|message| message.tool_calls.as_slice());
    assert_eq!(tools, Some([expected].as_slice()));
}

#[test]
fn turns_wait_for_plan_approval_or_close_ephemeral_sessions() {
    let mut session = session();
    let plan_event = || AgentEvent::PlanRequested {
        local_id: SESSION_ID,
        plan: pending_plan(),
    };
    let completed = || AgentEvent::TurnCompleted {
        local_id: SESSION_ID,
        stop_reason: Some("end_turn".into()),
    };
    apply(&mut session, plan_event());
    assert!(matches!(
        apply(&mut session, completed()),
        Effect::TurnCompleted {
            outcome: TurnOutcome::WaitingForPlan,
            ..
        }
    ));
    assert_eq!(session.run_state, AgentRunState::WaitingForApproval);
    assert!(session.pending_plan.is_some());
    assert_eq!(
        session.messages.last().map(|message| message.is_streaming),
        Some(false)
    );

    assert!(session.finish_plan_review("plan", PlanDecision::Accepted, Instant::now()));
    assert_eq!(
        session.find_plan("plan").map(|plan| plan.decision),
        Some(PlanDecision::Accepted)
    );
    assert!(session.take_plan_continue());
    assert!(!session.take_plan_continue());

    session.ephemeral = true;
    apply(&mut session, plan_event());
    assert!(matches!(
        apply(&mut session, completed()),
        Effect::TurnCompleted {
            outcome: TurnOutcome::CloseEphemeral,
            ..
        }
    ));
    assert!(session.pending_plan.is_none());
    assert_eq!(session.run_state, AgentRunState::Idle);
}

#[test]
fn accepting_before_the_planning_turn_ends_queues_one_follow_up() {
    let mut session = session();
    apply(
        &mut session,
        AgentEvent::PlanRequested {
            local_id: SESSION_ID,
            plan: pending_plan(),
        },
    );
    let now = Instant::now();
    assert!(!session.finish_plan_review("plan", PlanDecision::Accepted, now));
    assert!(!session.take_plan_continue());
    assert_eq!(
        finish_turn(&mut session, now + Duration::from_secs(3), false),
        TurnOutcome::Finished
    );
    assert_eq!(session.last_turn_duration, Some(Duration::from_secs(3)));
    assert!(session.take_plan_continue());
    assert!(!session.take_plan_continue());
}

#[test]
fn rejecting_ended_plan_leaves_session_idle_for_follow_up_prompts() {
    let mut session = session();
    apply(
        &mut session,
        AgentEvent::PlanRequested {
            local_id: SESSION_ID,
            plan: pending_plan(),
        },
    );
    assert!(matches!(
        apply(
            &mut session,
            AgentEvent::TurnCompleted {
                local_id: SESSION_ID,
                stop_reason: Some("end_turn".into()),
            },
        ),
        Effect::TurnCompleted {
            outcome: TurnOutcome::WaitingForPlan,
            ..
        }
    ));
    assert_eq!(session.run_state, AgentRunState::WaitingForApproval);
    assert!(session.run_state.is_busy());

    assert!(!session.finish_plan_review("plan", PlanDecision::Rejected, Instant::now()));
    assert!(session.pending_plan.is_none());
    assert!(!session.take_plan_continue());
    assert_eq!(session.run_state, AgentRunState::Idle);
    assert!(!session.run_state.is_busy());
    assert_eq!(
        session.find_plan("plan").map(|plan| plan.decision),
        Some(PlanDecision::Rejected)
    );
}

#[test]
fn todo_updates_merge_or_replace_the_pending_plan_and_its_message() {
    let mut session = session();
    let mut plan = pending_plan();
    plan.todos = vec![todo("first", "Read", PlanTodoStatus::Pending)];
    apply(
        &mut session,
        AgentEvent::PlanRequested {
            local_id: SESSION_ID,
            plan,
        },
    );

    let updated = todo("first", "Read sources", PlanTodoStatus::Completed);
    let added = todo("second", "Run tests", PlanTodoStatus::Pending);
    apply(
        &mut session,
        AgentEvent::TodosUpdated {
            local_id: SESSION_ID,
            todos: vec![updated.clone(), added.clone()],
            merge: true,
        },
    );
    let plan_todos = |plan: &AgentPlan| plan.todos.clone();
    assert_eq!(
        session.pending_plan.as_ref().map(plan_todos),
        Some(vec![updated, added.clone()])
    );

    apply(
        &mut session,
        AgentEvent::TodosUpdated {
            local_id: SESSION_ID,
            todos: vec![added.clone()],
            merge: false,
        },
    );
    let message_plan = session
        .messages
        .last()
        .and_then(|message| message.plan.as_ref());
    assert_eq!(
        session.pending_plan.as_ref().map(plan_todos),
        Some(vec![added.clone()])
    );
    assert_eq!(message_plan.map(plan_todos), Some(vec![added]));
}

#[test]
fn acp_checklist_updates_remove_only_informational_plans() {
    let mut session = session();
    let checklist = |todos| AgentEvent::AcpPlanUpdated {
        local_id: SESSION_ID,
        todos,
    };
    apply(&mut session, checklist(Vec::new()));
    assert_eq!(*session.messages, []);
    apply(
        &mut session,
        checklist(vec![todo("one", "Review", PlanTodoStatus::Pending)]),
    );
    assert_eq!(
        session.find_plan("").map(|plan| plan.decision),
        Some(PlanDecision::Informational)
    );
    apply(&mut session, checklist(Vec::new()));
    assert!(session.find_plan("").is_none());

    let plan = pending_plan();
    apply(
        &mut session,
        AgentEvent::PlanRequested {
            local_id: SESSION_ID,
            plan: plan.clone(),
        },
    );
    apply(
        &mut session,
        checklist(vec![todo("one", "Review", PlanTodoStatus::Completed)]),
    );
    apply(&mut session, checklist(Vec::new()));
    assert_eq!(
        session
            .messages
            .last()
            .and_then(|message| message.plan.as_ref()),
        Some(&plan)
    );
}

fn perm_option(id: &str, kind: PermissionOptionKind) -> PermissionOption {
    PermissionOption {
        option_id: id.into(),
        label: id.into(),
        kind,
    }
}

#[test]
fn permission_policy_preserves_manual_review_and_auto_approval_choice_order() {
    let mut session = session();
    let request = PermissionRequest {
        request_id: "request".into(),
        title: "Edit file".into(),
        detail: String::new(),
        tool_name: None,
        command: None,
        file_path: Some(PathBuf::from("src/lib.rs")),
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: vec![
            perm_option("reject", PermissionOptionKind::RejectOnce),
            perm_option("once", PermissionOptionKind::AllowOnce),
            perm_option("always", PermissionOptionKind::AllowAlways),
        ],
    };
    let request_event = |request| AgentEvent::PermissionRequested {
        local_id: SESSION_ID,
        request,
    };
    let effect = reduce_agent_event(
        Some(&mut session),
        request_event(request.clone()),
        ApprovalMode::Auto,
        None,
        Clock::system(),
    );
    assert!(
        matches!(effect, Effect::Approve { request_id, option_id } if request_id == "request" && option_id == "always")
    );
    assert!(session.pending_permission.is_none());

    let mut protected_request = request.clone();
    protected_request.file_path = Some(PathBuf::from(".env"));
    assert!(matches!(
        reduce_agent_event(
            Some(&mut session),
            request_event(protected_request.clone()),
            ApprovalMode::Auto,
            None,
            Clock::system()
        ),
        Effect::WaitForApproval
    ));
    assert_eq!(session.pending_permission, Some(protected_request));
    assert_eq!(session.run_state, AgentRunState::WaitingForApproval);
    let boundary_request = PermissionRequest {
        crosses_sandbox_boundary: true,
        command: Some(String::from("git commit -m Update")),
        ..request.clone()
    };
    assert!(matches!(
        reduce_agent_event(
            Some(&mut session),
            request_event(boundary_request.clone()),
            ApprovalMode::Auto,
            None,
            Clock::system()
        ),
        Effect::WaitForApproval
    ));
    assert_eq!(session.pending_permission.as_ref(), Some(&boundary_request));

    assert!(matches!(
        reduce_agent_event(
            Some(&mut session),
            request_event(boundary_request),
            ApprovalMode::AutoApprove,
            None, Clock::system()),
        Effect::Approve { request_id, option_id } if request_id == "request" && option_id == "once"
    ));
    assert!(matches!(
        apply(&mut session, request_event(request)),
        Effect::WaitForApproval
    ));
}

#[test]
fn hidden_oneshot_sessions_refuse_every_tool_even_in_full_auto() {
    let mut session = session();
    session.ephemeral = true;
    let request = PermissionRequest {
        request_id: "request".into(),
        title: "Run command".into(),
        detail: String::new(),
        tool_name: None,
        command: Some(String::from("rm -rf target")),
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: vec![
            perm_option("always", PermissionOptionKind::AllowAlways),
            perm_option("never", PermissionOptionKind::RejectAlways),
            perm_option("no", PermissionOptionKind::RejectOnce),
        ],
    };
    let effect = reduce_agent_event(
        Some(&mut session),
        AgentEvent::PermissionRequested {
            local_id: SESSION_ID,
            request,
        },
        ApprovalMode::AutoApprove,
        None,
        Clock::system(),
    );
    assert!(
        matches!(effect, Effect::Approve { request_id, option_id } if request_id == "request" && option_id == "no")
    );
    assert!(session.pending_permission.is_none());
}

#[test]
fn hidden_oneshot_sessions_without_reject_option_fail_instead_of_approving_or_waiting() {
    let request = PermissionRequest {
        request_id: "request".into(),
        title: "Run command".into(),
        detail: String::new(),
        tool_name: None,
        command: Some(String::from("rm -rf target")),
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: vec![perm_option("once", PermissionOptionKind::AllowOnce)],
    };
    let reduce = |session: &mut AgentSessionState, mode| {
        reduce_agent_event(
            Some(session),
            AgentEvent::PermissionRequested {
                local_id: SESSION_ID,
                request: request.clone(),
            },
            mode,
            None,
            Clock::system(),
        )
    };
    for mode in [
        ApprovalMode::Ask,
        ApprovalMode::Auto,
        ApprovalMode::AutoApprove,
    ] {
        let mut hidden = session();
        hidden.ephemeral = true;
        assert!(
            matches!(
                reduce(&mut hidden, mode),
                Effect::Error(ChatError::ToolRefused)
            ),
            "{mode:?}"
        );
        assert!(hidden.pending_permission.is_none(), "{mode:?}");
        assert_ne!(
            hidden.run_state,
            AgentRunState::WaitingForApproval,
            "{mode:?}"
        );
    }

    // Ordinary chats keep their configured behavior for the same request.
    let mut visible = session();
    assert!(matches!(
        reduce(&mut visible, ApprovalMode::Ask),
        Effect::WaitForApproval
    ));
    assert_eq!(visible.pending_permission.as_ref(), Some(&request));
    assert!(matches!(
        reduce(&mut session(), ApprovalMode::AutoApprove),
        Effect::Approve { option_id, .. } if option_id == "once"
    ));
}

#[test]
fn errors_survive_turn_completion_and_exit_cancels_pending_plan() {
    let mut session = session();
    apply(
        &mut session,
        AgentEvent::Error {
            local_id: SESSION_ID,
            message: "CLI failed".into(),
        },
    );
    assert_eq!(
        finish_turn(&mut session, Instant::now(), false),
        TurnOutcome::Finished
    );
    assert_eq!(session.run_state, AgentRunState::Error);
    assert_eq!(
        session.last_error,
        Some(ChatError::Message("CLI failed".into()))
    );

    apply(
        &mut session,
        AgentEvent::PlanRequested {
            local_id: SESSION_ID,
            plan: pending_plan(),
        },
    );
    session.send_now = Some(10);
    assert!(matches!(
        apply(
            &mut session,
            AgentEvent::Exited {
                local_id: SESSION_ID,
                exit_code: None,
            }
        ),
        Effect::Exited
    ));
    assert_eq!(session.run_state, AgentRunState::Error);
    assert!(!session.hub_connected);
    assert_eq!(session.send_now, None);
    assert!(session.pending_plan.is_none());
    assert_eq!(
        session.find_plan("plan").map(|plan| plan.decision),
        Some(PlanDecision::Cancelled)
    );
}

#[test]
fn delegated_subagents_follow_the_parents_approval_mode() {
    let request = || PermissionRequest {
        request_id: "request".into(),
        title: "Run command".into(),
        detail: String::new(),
        tool_name: None,
        command: Some(String::from("cargo test")),
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: vec![
            perm_option("once", PermissionOptionKind::AllowOnce),
            perm_option("no", PermissionOptionKind::RejectOnce),
        ],
    };
    let request_event = |request| AgentEvent::PermissionRequested {
        local_id: SESSION_ID,
        request,
    };
    let mut child = session();
    child.ephemeral = true;
    child.delegation.child = Some(creso_agents::delegation::ChildLink {
        read_only: false,
        run_id: 1,
        parent_chat_id: String::from("parent"),
        launch_call_id: String::from("call"),
        agent: String::from("Cursor"),
    });
    // Ask stays Ask: the prompt waits for the user instead of being approved or refused.
    assert!(matches!(
        apply(&mut child, request_event(request())),
        Effect::WaitForApproval
    ));
    assert!(child.pending_permission.is_some());
    // Auto-approve in the parent chat approves for the subagent too.
    child.pending_permission = None;
    let effect = reduce_agent_event(
        Some(&mut child),
        request_event(request()),
        ApprovalMode::AutoApprove,
        None,
        Clock::system(),
    );
    assert!(matches!(effect, Effect::Approve { option_id, .. } if option_id == "once"));
    if let Some(link) = &mut child.delegation.child {
        link.read_only = true;
    }
    let effect = reduce_agent_event(
        Some(&mut child),
        request_event(request()),
        ApprovalMode::AutoApprove,
        None,
        Clock::system(),
    );
    assert!(matches!(effect, Effect::Approve { option_id, .. } if option_id == "no"));
    assert!(child.pending_permission.is_none());
}
