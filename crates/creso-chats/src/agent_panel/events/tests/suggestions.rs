use super::*;

fn claude_session() -> AgentSessionState {
    let mut session = AgentSessionState::new(
        SESSION_ID,
        "chat".into(),
        PathBuf::from("/workspace"),
        ProviderId::Claude,
        None,
        None,
        "New chat".into(),
    );
    session.run_state = AgentRunState::Working;
    session
}

fn suggestion(text: Option<&str>) -> AgentEvent {
    AgentEvent::PromptSuggestionsUpdated {
        local_id: SESSION_ID,
        suggestion: text.map(str::to_owned),
    }
}

fn end_turn(stop_reason: Option<&str>) -> AgentEvent {
    AgentEvent::TurnCompleted {
        local_id: SESSION_ID,
        stop_reason: stop_reason.map(str::to_owned),
    }
}

#[test]
fn accepts_suggestion_only_after_clean_turn_and_clears_on_work_or_empty_update() {
    let mut session = claude_session();
    // While working, a suggestion is ignored.
    apply(&mut session, suggestion(Some("too early")));
    assert_eq!(session.prompt_suggestion, None);

    // After a clean finished turn, a suggestion is accepted.
    apply(&mut session, end_turn(Some("end_turn")));
    apply(&mut session, suggestion(Some("write step 2 as code")));
    assert_eq!(
        session.prompt_suggestion.as_deref(),
        Some("write step 2 as code")
    );

    // Auto-parking an idle session keeps the suggestion so the user can still accept it.
    session.mark_parked();
    assert_eq!(
        session.prompt_suggestion.as_deref(),
        Some("write step 2 as code")
    );

    // An empty update clears it.
    apply(&mut session, suggestion(None));
    assert_eq!(session.prompt_suggestion, None);

    // Starting work again clears the suggestion and rejects late updates.
    apply(&mut session, end_turn(Some("end_turn")));
    apply(&mut session, suggestion(Some("run tests")));
    assert_eq!(session.prompt_suggestion.as_deref(), Some("run tests"));
    apply(&mut session, text_delta("working again"));
    assert_eq!(session.prompt_suggestion, None);
    apply(&mut session, suggestion(Some("stale")));
    assert_eq!(session.prompt_suggestion, None);
}

#[test]
fn rejects_or_clears_suggestion_on_cancel_error_permission_plan_queue_and_switch() {
    // Cancelled turn does not accept suggestions.
    let mut cancelled = claude_session();
    apply(&mut cancelled, end_turn(Some("cancelled")));
    apply(&mut cancelled, suggestion(Some("nope")));
    assert_eq!(cancelled.prompt_suggestion, None);

    // Error clears any suggestion and rejects late ones.
    let mut errored = claude_session();
    apply(&mut errored, end_turn(Some("end_turn")));
    apply(&mut errored, suggestion(Some("ok")));
    apply(
        &mut errored,
        AgentEvent::Error {
            local_id: SESSION_ID,
            message: "failed".into(),
        },
    );
    assert_eq!(errored.prompt_suggestion, None);

    // Permission request clears suggestion.
    let mut with_perm = claude_session();
    apply(&mut with_perm, end_turn(Some("end_turn")));
    apply(&mut with_perm, suggestion(Some("next")));
    apply(
        &mut with_perm,
        AgentEvent::PermissionRequested {
            local_id: SESSION_ID,
            request: PermissionRequest {
                request_id: "r1".into(),
                title: "Run".into(),
                detail: String::new(),
                tool_name: None,
                command: None,
                file_path: None,
                crosses_sandbox_boundary: false,
                mcp_server: None,
                options: Vec::new(),
            },
        },
    );
    assert_eq!(with_perm.prompt_suggestion, None);

    // Plan request clears suggestion.
    let mut with_plan = claude_session();
    apply(&mut with_plan, end_turn(Some("end_turn")));
    apply(&mut with_plan, suggestion(Some("next")));
    apply(
        &mut with_plan,
        AgentEvent::PlanRequested {
            local_id: SESSION_ID,
            plan: pending_plan(),
        },
    );
    assert_eq!(with_plan.prompt_suggestion, None);

    // Queued message clears suggestion and rejects late ones.
    let mut queued = claude_session();
    apply(&mut queued, end_turn(Some("end_turn")));
    apply(&mut queued, suggestion(Some("next")));
    queued.queue_user_prompt("queued".into(), Vec::new(), AgentRunState::Idle);
    assert_eq!(queued.prompt_suggestion, None);
    apply(&mut queued, suggestion(Some("late")));
    assert_eq!(queued.prompt_suggestion, None);

    // Switching provider clears suggestion and does not pass it on.
    let mut switched = claude_session();
    apply(&mut switched, end_turn(Some("end_turn")));
    apply(&mut switched, suggestion(Some("next")));
    switched.adopt_switched_provider(2, ProviderId::Codex, None, None);
    assert_eq!(switched.prompt_suggestion, None);

    // Unsupported providers never accept suggestions.
    let mut unsupported = session();
    apply(&mut unsupported, end_turn(Some("end_turn")));
    apply(&mut unsupported, suggestion(Some("from cursor")));
    assert_eq!(unsupported.prompt_suggestion, None);
}
