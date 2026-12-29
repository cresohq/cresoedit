use std::path::PathBuf;

use creso_agents::{AgentRunState, ProviderId, ToolCallStatus};

use super::*;

/// A steering-capable session whose turn for "Fix the parser" runs and is using a tool.
fn working_session() -> AgentSessionState {
    let mut session = AgentSessionState::new(
        1,
        "chat".into(),
        PathBuf::from("/workspace"),
        ProviderId::Claude,
        None,
        None,
        "Chat".into(),
    );
    session.supports_steering = true;
    session.run_state = AgentRunState::Working;
    session.push_message(
        ChatMessageRole::User,
        "Fix the parser".into(),
        Vec::new(),
        false,
    );
    let reply = session.push_message(
        ChatMessageRole::Assistant,
        "Looking".into(),
        Vec::new(),
        true,
    );
    reply.tool_calls.push(ToolCallInfo {
        call_id: "read".into(),
        name: "Read".into(),
        summary: String::new(),
        output: None,
        status: ToolCallStatus::Running,
        touched_files: Vec::new(),
        subagent: None,
        parent_call_id: None,
        mcp: None,
    });
    session
}

#[test]
fn a_delegation_wake_owns_its_checkpoint() {
    let mut session = working_session();
    let id = session
        .push_message(
            ChatMessageRole::System,
            format!("{}#2 completed", ChatMessage::DELEGATION_WAKE),
            Vec::new(),
            false,
        )
        .id;
    session.push_message(ChatMessageRole::System, "Notice".into(), Vec::new(), false);
    assert_eq!(session.turn_prompt_mut().map(|m| m.id), Some(id));
}

fn queued_ids(session: &AgentSessionState) -> Vec<u64> {
    session.prompt_queue.iter().map(|item| item.id).collect()
}

#[test]
fn steering_needs_a_capable_cli_and_a_turn_that_runs_without_pending_answers() {
    let mut session = working_session();
    let id = session.prompt_queue.enqueue("Use v2".into(), Vec::new());
    assert!(session.offers_steering() && session.can_steer());

    session.run_state = AgentRunState::WaitingForApproval;
    assert!(session.offers_steering());
    assert!(!session.can_steer());
    assert_eq!(session.take_for_steer(id), None);

    session.run_state = AgentRunState::Working;
    session.send_now = Some(id);
    assert!(!session.can_steer());
    session.send_now = None;

    session.supports_steering = false;
    assert!(!session.offers_steering());
    session.supports_steering = true;

    session.run_state = AgentRunState::Idle;
    assert!(!session.offers_steering());
    assert_eq!(queued_ids(&session), [id]);
}

#[test]
fn injected_steer_splits_the_turn_without_moving_its_running_tool() {
    let mut session = working_session();
    let id = session.prompt_queue.enqueue("Use v2".into(), Vec::new());
    let prompt = session.take_for_steer(id).map(|prompt| prompt.text);
    assert_eq!(prompt.as_deref(), Some("Use v2"));
    assert!(session.prompt_queue.is_empty());

    assert!(!session.finish_steer(id, SteerOutcome::Injected));
    assert_eq!(session.pending_steers, []);
    let roles: Vec<_> = session.messages.iter().map(|m| m.role).collect();
    assert_eq!(
        roles,
        [
            ChatMessageRole::User,
            ChatMessageRole::Assistant,
            ChatMessageRole::User
        ]
    );
    assert_eq!(
        session.messages.last().map(|m| m.text.as_str()),
        Some("Use v2")
    );
    assert!(session.messages.iter().all(|m| !m.is_streaming));

    let tool = session
        .steered_turn_tool_call("read")
        .map(|tool| tool.name.clone());
    assert_eq!(tool.as_deref(), Some("Read"));
    assert!(session.steered_turn_tool_call("other").is_none());
    let turn_prompt = session.turn_prompt_mut().map(|m| m.text.clone());
    assert_eq!(turn_prompt.as_deref(), Some("Fix the parser"));
}

#[test]
fn refused_steers_go_back_to_the_head_of_the_queue_in_order() {
    let mut session = working_session();
    let first = session.prompt_queue.enqueue("First".into(), Vec::new());
    let second = session.prompt_queue.enqueue("Second".into(), Vec::new());
    let third = session.prompt_queue.enqueue("Third".into(), Vec::new());
    assert!(session.take_for_steer(third).is_some());
    assert!(session.finish_steer(third, SteerOutcome::Requeue));
    assert_eq!(queued_ids(&session), [third, first, second]);
    assert_eq!(session.messages.len(), 2);

    // Unknown answers change nothing.
    assert!(!session.finish_steer(third, SteerOutcome::Requeue));

    assert!(session.take_for_steer(first).is_some());
    assert!(session.take_for_steer(second).is_some());
    let saved: Vec<u64> = session
        .to_stored_chat(false)
        .queue
        .prompts
        .iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(saved, [first, second, third]);

    session.requeue_pending_steers();
    assert_eq!(session.pending_steers, []);
    assert_eq!(queued_ids(&session), [first, second, third]);
}

#[test]
fn a_late_injection_after_the_turn_only_adds_the_message() {
    let mut session = working_session();
    let id = session.prompt_queue.enqueue("Use v2".into(), Vec::new());
    assert!(session.take_for_steer(id).is_some());
    session.run_state = AgentRunState::Idle;
    assert!(!session.finish_steer(id, SteerOutcome::Injected));
    assert_eq!(session.steered_turn, None);
    assert_eq!(
        session.messages.last().map(|m| m.text.as_str()),
        Some("Use v2")
    );
}
