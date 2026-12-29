use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use creso_agents::{
    AgentRunState, BackgroundTask, BackgroundTaskState, ChatMessageRole, PendingUsageLimitContinue,
    ProviderId, ResetTimeSource, ScheduledWakeup, WAKEUP_GRACE, WakeupChange,
};

use super::{restore_manual_session, turn_end_of, wakeup_only_deadline};
use crate::agent_panel::AgentSessionState;
use crate::words::ChatError;

#[test]
fn a_disabled_provider_and_a_missing_cli_are_unavailable() {
    let provider = ProviderId::Codex;
    assert!(ChatError::AutomationProviderDisabled(provider).is_provider_unavailable());
    assert!(ChatError::AutomationCliMissing(provider).is_provider_unavailable());
    let failed = ChatError::StartFailed {
        provider,
        reason: String::from("broken pipe"),
    };
    assert!(!failed.is_provider_unavailable());
}

fn idle_session() -> AgentSessionState {
    let mut session = AgentSessionState::new(
        1,
        "pilot-chat".into(),
        PathBuf::from("/worktree"),
        ProviderId::Claude,
        None,
        None,
        "Issue #1".into(),
    );
    session.run_state = AgentRunState::Idle;
    session.push_message(
        ChatMessageRole::Assistant,
        "Waiting for CI, I will report back.".into(),
        Vec::new(),
        false,
    );
    session
}

fn running_task() -> BackgroundTask {
    BackgroundTask {
        id: "b1".into(),
        name: "gh run watch".into(),
        kind: "shell".into(),
        description: "gh run watch".into(),
        can_stop: true,
        state: BackgroundTaskState::Running,
        output_file: None,
    }
}

#[test]
fn watched_chat_waits_for_its_delegated_runs_and_queued_wake() {
    let mut session = idle_session();
    let done = |session: &AgentSessionState| {
        turn_end_of(session, None, false, true, SystemTime::now()).is_some()
    };
    session.delegation.active = 1;
    assert!(!done(&session));
    session.delegation.active = 0;
    session.delegation.wake = Some("Done".into());
    assert!(!done(&session));
    session.delegation.wake = None;
    // A queued prompt goes out once the agent runs on the picked model.
    session.model_restart.holds_queue = true;
    assert!(!done(&session));
    session.model_restart.holds_queue = false;
    assert!(done(&session));
}

#[test]
fn ending_automation_retires_the_cli_and_keeps_the_chat_resumable() {
    for state in [
        AgentRunState::Working,
        AgentRunState::Idle,
        AgentRunState::Connecting,
    ] {
        let mut session = idle_session();
        session.full_auto = true;
        session.run_env.push(("PILOT".into(), "1".into()));
        session.remote_session_id = Some("thread".into());
        session.run_state = state;
        session.background.apply_task(running_task());
        let id = session.prompt_queue.enqueue("automatic".into(), Vec::new());
        session.automatic_prompt = Some(id);
        if state != AgentRunState::Connecting {
            session.remove_queued_prompt(id);
        }
        let manual = session.prompt_queue.enqueue("follow-up".into(), Vec::new());
        restore_manual_session(&mut session);
        assert!(!session.full_auto && !session.hub_connected && session.run_env.is_empty());
        assert_eq!(session.background.tasks(), []);
        assert_eq!(session.run_state, AgentRunState::Idle);
        assert_eq!(session.remote_session_id.as_deref(), Some("thread"));
        assert_eq!(session.prompt_queue.len(), 1);
        assert_eq!(session.next_queued_prompt().map(|p| p.id), Some(manual));
        assert!(!session.to_stored_chat(false).queue.resume);
    }
}

#[test]
fn turn_end_waits_while_the_agent_has_background_work() {
    let now = SystemTime::now();
    let mut session = idle_session();
    session.background.apply_task(running_task());
    assert!(turn_end_of(&session, None, false, false, now).is_none());

    // Errors and a user stop still end the run right away.
    assert!(turn_end_of(&session, Some(ChatError::CliExited), false, false, now).is_some());
    let stopped = turn_end_of(&session, None, true, false, now).map(|(_, end)| end.cancelled);
    assert_eq!(stopped, Some(true));

    let mut done = running_task();
    done.state = BackgroundTaskState::Completed;
    session.background.apply_task(done);
    let end = turn_end_of(&session, None, false, false, now).map(|(chat, end)| (chat, end.ok));
    assert_eq!(end, Some(("pilot-chat".into(), true)));
}

#[test]
fn turn_end_waits_for_a_background_subagent() {
    let now = SystemTime::now();
    let launch = |state| creso_agents::ToolCallInfo {
        call_id: String::from("launch"),
        subagent: Some(creso_agents::SubagentInfo {
            state: Some(state),
            ..creso_agents::SubagentInfo::default()
        }),
        ..creso_agents::ToolCallInfo::default()
    };
    let mut session = idle_session();
    let running = launch(creso_agents::SubagentState::Running);
    session.background.observe_subagent(&running);
    assert!(turn_end_of(&session, None, false, false, now).is_none());
    let done = launch(creso_agents::SubagentState::Completed);
    session.background.observe_subagent(&done);
    assert!(turn_end_of(&session, None, false, false, now).is_some());
}

#[test]
fn turn_end_waits_for_a_pending_wakeup_until_it_stops_counting() {
    let now = SystemTime::now();
    let mut session = idle_session();
    let at = now + Duration::from_secs(600);
    session
        .background
        .apply_wakeup(WakeupChange::Scheduled(ScheduledWakeup {
            at,
            reason: "check CI".into(),
        }));
    assert!(turn_end_of(&session, None, false, false, now).is_none());
    assert_eq!(wakeup_only_deadline(&session, now), Some(at + WAKEUP_GRACE));
    assert!(turn_end_of(&session, None, false, false, at + WAKEUP_GRACE).is_some());

    // With a running task the task's end is the signal, not a deadline.
    session.background.apply_task(running_task());
    assert_eq!(wakeup_only_deadline(&session, now), None);
}

#[test]
fn non_pilot_turn_watcher_waits_for_usage_limit_continue_while_pilot_fires() {
    let now = SystemTime::now();
    let mut session = idle_session();
    session.run_state = AgentRunState::Error;
    session.last_error = Some(ChatError::Message(String::from(
        "You've hit your usage limit.",
    )));
    session.usage_limit_continue = Some(PendingUsageLimitContinue {
        send_at: now + Duration::from_secs(600),
        source: ResetTimeSource::MessageText,
    });

    // Non-Pilot watcher stays pending on error while waiting to continue.
    assert!(turn_end_of(&session, session.last_error.clone(), false, false, now).is_none());
    // Cancelling the wait fires the non-Pilot watcher as cancelled.
    let cancelled = turn_end_of(&session, None, true, false, now).map(|(_, end)| end.cancelled);
    assert_eq!(cancelled, Some(true));
    // Pilot watchers manage usage limits themselves and fire immediately.
    assert!(turn_end_of(&session, session.last_error.clone(), false, true, now).is_some());
}
