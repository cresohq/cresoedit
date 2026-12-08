use std::path::PathBuf;
use std::time::Duration;

use creso_agents::{
    ConfigOption, PermissionOption, PlanTodoStatus, ProviderId, SteerOutcome, ToolCallStatus,
};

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
        Instant::now(),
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
        is_project: false,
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
    assert_eq!(event_session_id(&event), Some(SESSION_ID));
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
    };
    assert!(matches!(
        apply(&mut session, tool_event(initial.clone())),
        Effect::None
    ));
    apply(
        &mut session,
        tool_event(ToolCallInfo {
            call_id: initial.call_id.clone(),
            name: String::new(),
            summary: String::new(),
            output: None,
            status: ToolCallStatus::Completed,
            touched_files: vec![PathBuf::from("main.rs"), PathBuf::from("lib.rs")],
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
        finish_turn(&mut session, now + Duration::from_secs(3)),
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
    assert_eq!(session.messages, []);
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

#[test]
fn permission_policy_preserves_manual_review_and_auto_approval_choice_order() {
    let mut session = session();
    let option = |id: &str, kind| PermissionOption {
        option_id: id.into(),
        label: id.into(),
        kind,
    };
    let request = PermissionRequest {
        request_id: "request".into(),
        title: "Edit file".into(),
        detail: String::new(),
        tool_name: None,
        command: None,
        file_path: Some(PathBuf::from("src/lib.rs")),
        crosses_sandbox_boundary: false,
        options: vec![
            option("reject", PermissionOptionKind::RejectOnce),
            option("once", PermissionOptionKind::AllowOnce),
            option("always", PermissionOptionKind::AllowAlways),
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
        Instant::now(),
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
            Instant::now(),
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
            Instant::now(),
        ),
        Effect::WaitForApproval
    ));
    assert_eq!(session.pending_permission.as_ref(), Some(&boundary_request));

    assert!(matches!(
        reduce_agent_event(
            Some(&mut session),
            request_event(boundary_request),
            ApprovalMode::AutoApprove,
            None,
            Instant::now(),
        ),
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
    let option = |id: &str, kind| PermissionOption {
        option_id: id.into(),
        label: id.into(),
        kind,
    };
    let request = PermissionRequest {
        request_id: "request".into(),
        title: "Run command".into(),
        detail: String::new(),
        tool_name: None,
        command: Some(String::from("rm -rf target")),
        file_path: None,
        crosses_sandbox_boundary: false,
        options: vec![
            option("always", PermissionOptionKind::AllowAlways),
            option("never", PermissionOptionKind::RejectAlways),
            option("no", PermissionOptionKind::RejectOnce),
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
        Instant::now(),
    );
    assert!(
        matches!(effect, Effect::Approve { request_id, option_id } if request_id == "request" && option_id == "no")
    );
    assert!(session.pending_permission.is_none());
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
        finish_turn(&mut session, Instant::now()),
        TurnOutcome::Finished
    );
    assert_eq!(session.run_state, AgentRunState::Error);
    assert_eq!(session.last_error.as_deref(), Some("CLI failed"));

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
fn commands_update_replaces_the_list_but_keeps_an_identical_one() -> Result<(), &'static str> {
    let command = |name: &str| creso_agents::AgentCommand {
        name: name.into(),
        description: String::new(),
        input_hint: None,
    };
    let update = |names: &[&str]| AgentEvent::CommandsUpdated {
        local_id: SESSION_ID,
        commands: names.iter().map(|name| command(name)).collect(),
    };
    let mut session = session();
    assert!(session.commands.is_none());
    apply(&mut session, update(&["review", "compact"]));
    let first = session.commands.clone().ok_or("missing commands")?;
    assert_eq!(first.len(), 2);

    apply(&mut session, update(&["review", "compact"]));
    assert!(
        session
            .commands
            .as_ref()
            .is_some_and(|commands| Arc::ptr_eq(&first, commands))
    );

    apply(&mut session, update(&[]));
    assert_eq!(session.commands.as_deref().map(<[_]>::len), Some(0));
    Ok(())
}

#[test]
fn user_stops_are_noted_once_in_the_chat() {
    let mut session = session();
    session.push_message(ChatMessageRole::User, "hi".into(), Vec::new(), false);
    apply(&mut session, text_delta("partial"));
    let cancelled = || AgentEvent::TurnCompleted {
        local_id: SESSION_ID,
        stop_reason: Some("Cancelled".into()),
    };
    apply(&mut session, cancelled());
    apply(&mut session, cancelled());
    let tail: Vec<_> = session
        .messages
        .iter()
        .map(|m| (m.role, m.text.as_str(), m.is_streaming))
        .collect();
    assert_eq!(
        tail,
        [
            (ChatMessageRole::User, "hi", false),
            (ChatMessageRole::Assistant, "partial", false),
            (ChatMessageRole::System, USER_STOP_NOTICE, false),
        ]
    );
    assert_eq!(session.run_state, AgentRunState::Idle);

    apply(
        &mut session,
        AgentEvent::TurnCompleted {
            local_id: SESSION_ID,
            stop_reason: Some("end_turn".into()),
        },
    );
    assert_eq!(session.messages.len(), 3);
    assert!(!is_cancel_reason(None));
    assert!(is_cancel_reason(Some("INTERRUPTED")));
}

#[test]
fn steered_message_splits_replies_and_requeues_when_the_cli_exits() {
    let mut session = session();
    session.supports_steering = true;
    session.run_state = AgentRunState::Working;
    session.push_message(ChatMessageRole::User, "Fix it".into(), Vec::new(), false);
    let tool = |status| AgentEvent::ToolCallUpdated {
        local_id: SESSION_ID,
        tool_call: ToolCallInfo {
            call_id: "build".into(),
            name: String::new(),
            summary: String::new(),
            output: None,
            status,
            touched_files: Vec::new(),
        },
    };
    let steer_finished = |prompt_id, outcome| AgentEvent::SteerFinished {
        local_id: SESSION_ID,
        prompt_id,
        outcome,
    };
    apply(&mut session, tool(ToolCallStatus::Running));
    let steered = session
        .prompt_queue
        .enqueue("Skip the docs".into(), Vec::new());
    assert!(session.take_for_steer(steered).is_some());
    let event = steer_finished(steered, SteerOutcome::Injected);
    assert_eq!(event_session_id(&event), Some(SESSION_ID));
    assert!(matches!(
        apply(&mut session, event),
        Effect::SteerFinished { requeued: false }
    ));

    // The running tool finishes above the steered message; the reply continues below it.
    apply(&mut session, tool(ToolCallStatus::Completed));
    apply(&mut session, text_delta("Skipping the docs."));
    let shape: Vec<_> = session
        .messages
        .iter()
        .map(|m| (m.role, m.text.as_str(), m.tool_calls.len()))
        .collect();
    assert_eq!(
        shape,
        [
            (ChatMessageRole::User, "Fix it", 0),
            (ChatMessageRole::Assistant, "", 1),
            (ChatMessageRole::User, "Skip the docs", 0),
            (ChatMessageRole::Assistant, "Skipping the docs.", 0),
        ]
    );
    let status = session.messages.get(1).and_then(|m| m.tool_calls.first());
    assert_eq!(status.map(|t| t.status), Some(ToolCallStatus::Completed));

    let late = session.prompt_queue.enqueue("Also lint".into(), Vec::new());
    assert!(session.take_for_steer(late).is_some());
    apply(
        &mut session,
        AgentEvent::TurnCompleted {
            local_id: SESSION_ID,
            stop_reason: Some("end_turn".into()),
        },
    );
    assert_eq!(session.steered_turn, None);
    apply(
        &mut session,
        AgentEvent::Exited {
            local_id: SESSION_ID,
            exit_code: None,
        },
    );
    assert_eq!(session.pending_steers, []);
    let queued: Vec<u64> = session.prompt_queue.iter().map(|item| item.id).collect();
    assert_eq!(queued, [late]);
}
