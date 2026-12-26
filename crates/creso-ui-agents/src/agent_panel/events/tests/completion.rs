use creso_agents::SteerOutcome;

use super::*;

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
            (ChatMessageRole::System, USER_STOP_NOTICE.text(), false),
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
            status,
            ..ToolCallInfo::default()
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
    assert_eq!(event_session_id(&event), SESSION_ID);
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
