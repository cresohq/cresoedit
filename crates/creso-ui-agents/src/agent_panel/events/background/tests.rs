use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use creso_agents::{
    AgentEvent, AgentRunState, ApprovalMode, AutonomousTurnCause, BackgroundTask,
    BackgroundTaskState, ChatMessageRole, LocalSessionId, ProviderId, ScheduledWakeup,
    WakeupChange,
};

use crate::agent_panel::events::{Effect, reduce_agent_event};
use crate::agent_panel::state::AgentSessionState;

const SESSION_ID: LocalSessionId = 3;

fn connected_session() -> AgentSessionState {
    let mut session = AgentSessionState::new(
        SESSION_ID,
        "chat".into(),
        PathBuf::from("/workspace"),
        ProviderId::Claude,
        None,
        None,
        "Loop".into(),
    );
    session.run_state = AgentRunState::Idle;
    session.turn_started_at = None;
    session.remote_session_id = Some("remote".into());
    session.push_message(
        ChatMessageRole::User,
        "/loop check CI".into(),
        Vec::new(),
        false,
    );
    session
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

fn shell_task(state: BackgroundTaskState) -> AgentEvent {
    AgentEvent::BackgroundTaskUpdated {
        local_id: SESSION_ID,
        task: BackgroundTask {
            id: "b1".into(),
            name: "sleep 60".into(),
            kind: "shell".into(),
            description: "sleep 60".into(),
            can_stop: true,
            state,
            output_file: None,
        },
    }
}

fn wakeup_in(secs: u64) -> AgentEvent {
    AgentEvent::WakeupChanged {
        local_id: SESSION_ID,
        change: WakeupChange::Scheduled(ScheduledWakeup {
            at: SystemTime::now() + Duration::from_secs(secs),
            reason: "check CI".into(),
        }),
    }
}

fn autonomous(cause: AutonomousTurnCause) -> AgentEvent {
    AgentEvent::AutonomousTurnStarted {
        local_id: SESSION_ID,
        cause,
    }
}

#[test]
fn running_task_blocks_parking_until_it_ends() {
    let mut session = connected_session();
    assert!(session.can_auto_park_after_turn());

    assert!(matches!(
        apply(&mut session, shell_task(BackgroundTaskState::Running)),
        Effect::BackgroundChanged
    ));
    assert!(!session.can_park_subprocess());
    assert!(!session.can_auto_park_after_turn());
    assert!(session.has_background_work());
    assert_eq!(session.activity_label(), "Running in background");
    // The same state again is no change.
    assert!(matches!(
        apply(&mut session, shell_task(BackgroundTaskState::Running)),
        Effect::None
    ));

    apply(&mut session, shell_task(BackgroundTaskState::Completed));
    assert!(session.can_auto_park_after_turn());
    assert!(!session.has_background_work());
    assert_eq!(session.activity_label(), "Ready");
}

#[test]
fn pending_wakeup_blocks_parking_until_cancelled() {
    let mut session = connected_session();
    apply(&mut session, wakeup_in(1_200));
    assert!(!session.can_park_subprocess());

    apply(
        &mut session,
        AgentEvent::WakeupChanged {
            local_id: SESSION_ID,
            change: WakeupChange::Cancelled,
        },
    );
    assert!(session.can_park_subprocess());
}

#[test]
fn agent_started_turn_shows_why_streams_and_ends() {
    let mut session = connected_session();
    apply(&mut session, wakeup_in(1));

    assert!(matches!(
        apply(&mut session, autonomous(AutonomousTurnCause::Unknown)),
        Effect::TurnStarted
    ));
    assert_eq!(session.run_state, AgentRunState::Working);
    assert!(session.turn_started_at.is_some());
    // The due wake-up fired.
    assert!(session.background.wakeup(SystemTime::now()).is_none());

    // A more precise cause updates the same notice instead of adding one.
    assert!(matches!(
        apply(
            &mut session,
            autonomous(AutonomousTurnCause::ScheduledWakeup)
        ),
        Effect::BackgroundChanged
    ));
    let notices: Vec<_> = session
        .messages
        .iter()
        .filter(|m| m.role == ChatMessageRole::System)
        .map(|m| m.text.clone())
        .collect();
    assert_eq!(notices, ["Scheduled wake-up"]);

    apply(
        &mut session,
        AgentEvent::TextDelta {
            local_id: SESSION_ID,
            delta: "CI is green.".into(),
        },
    );
    apply(
        &mut session,
        AgentEvent::TurnCompleted {
            local_id: SESSION_ID,
            stop_reason: Some("end_turn".into()),
        },
    );
    assert_eq!(session.run_state, AgentRunState::Idle);
    assert_eq!(session.autonomous_notice, None);
    let last = session
        .messages
        .last()
        .map(|m| (m.role, m.text.clone(), m.is_streaming));
    assert_eq!(
        last,
        Some((ChatMessageRole::Assistant, "CI is green.".into(), false))
    );
    assert!(session.can_auto_park_after_turn());

    // The next agent-started turn gets its own notice and reply.
    apply(
        &mut session,
        autonomous(AutonomousTurnCause::TaskFinished(
            "sleep 60 finished".into(),
        )),
    );
    assert_eq!(
        session.messages.last().map(|m| m.text.as_str()),
        Some("Background task finished · sleep 60 finished")
    );
}

#[test]
fn exit_forgets_background_work() {
    let mut session = connected_session();
    apply(&mut session, shell_task(BackgroundTaskState::Running));
    apply(&mut session, wakeup_in(600));
    apply(&mut session, autonomous(AutonomousTurnCause::Unknown));
    apply(
        &mut session,
        AgentEvent::Exited {
            local_id: SESSION_ID,
            exit_code: Some(0),
        },
    );
    assert!(session.background.is_empty());
    assert_eq!(session.autonomous_notice, None);
}

#[test]
fn parking_forgets_background_work() {
    let mut session = connected_session();
    apply(&mut session, wakeup_in(600));
    session.mark_parked();
    assert!(session.background.is_empty());
}

#[test]
fn content_without_a_turn_is_shown_but_does_not_leave_the_chat_working() {
    let mut session = connected_session();
    apply(&mut session, shell_task(BackgroundTaskState::Running));
    apply(&mut session, shell_task(BackgroundTaskState::Stopped));
    // The adapter acknowledges the user's stop with a transcript line and no turn.
    let effect = apply(
        &mut session,
        AgentEvent::TextDelta {
            local_id: SESSION_ID,
            delta: "> Task stopped by user".into(),
        },
    );
    assert!(matches!(effect, Effect::BackgroundChanged));
    assert_eq!(session.run_state, AgentRunState::Idle);
    let last = session
        .messages
        .last()
        .map(|m| (m.text.clone(), m.is_streaming));
    assert_eq!(last, Some(("> Task stopped by user".into(), false)));
    assert!(session.can_auto_park_after_turn());
}

#[test]
fn user_cancel_of_a_pending_wakeup_leaves_the_chat_idle_and_parkable() {
    let mut session = connected_session();
    apply(&mut session, wakeup_in(1_200));
    assert!(session.has_background_work());
    assert!(!session.can_auto_park_after_turn());

    assert!(session.background.cancel_wakeup(SystemTime::now()));
    assert_eq!(session.run_state, AgentRunState::Idle);
    assert!(!session.has_background_work());
    assert!(session.background.wakeup(SystemTime::now()).is_none());
    assert!(session.can_auto_park_after_turn());
    assert_eq!(session.activity_label(), "Ready");

    // Parking keeps the note for the agent's next prompt.
    session.mark_parked();
    assert!(session.background.cancelled_note().is_some());
}

#[test]
fn cancelled_wakeup_that_fires_anyway_is_stopped() {
    let mut session = connected_session();
    apply(&mut session, shell_task(BackgroundTaskState::Running));
    apply(&mut session, wakeup_in(1));
    assert!(session.background.cancel_wakeup(SystemTime::now()));
    // The running task keeps the CLI, and so its timer.
    assert!(!session.can_park_subprocess());

    assert!(matches!(
        apply(&mut session, autonomous(AutonomousTurnCause::Unknown)),
        Effect::StopCancelledWakeup
    ));
    // Its more precise cause does not stop the turn a second time.
    assert!(matches!(
        apply(
            &mut session,
            autonomous(AutonomousTurnCause::ScheduledWakeup)
        ),
        Effect::BackgroundChanged
    ));
}

#[test]
fn cancelled_wakeup_firing_during_a_user_prompt_does_not_stop_it() {
    let mut session = connected_session();
    apply(&mut session, shell_task(BackgroundTaskState::Running));
    apply(&mut session, wakeup_in(1));
    assert!(session.background.cancel_wakeup(SystemTime::now()));
    session.run_state = AgentRunState::Working;

    assert!(matches!(
        apply(
            &mut session,
            autonomous(AutonomousTurnCause::ScheduledWakeup)
        ),
        Effect::TurnStarted
    ));
}

#[test]
fn cancel_note_is_saved_with_the_chat_until_told() {
    let mut session = connected_session();
    apply(&mut session, wakeup_in(600));
    assert!(session.background.cancel_wakeup(SystemTime::now()));
    let stored = session.to_stored_chat(false);
    assert!(stored.cancelled_wakeup_secs.is_some());

    let mut restored = AgentSessionState::from_stored(4, stored, false);
    assert!(restored.background.cancelled_note().is_some());
    restored.background.forget_cancelled_note();
    assert_eq!(restored.to_stored_chat(false).cancelled_wakeup_secs, None);
}
