use crate::agent_panel::state::Activity;
use std::error::Error;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use creso_agents::{
    AgentRunState, ChatMessageRole, ProviderId, ResetTimeSource, USAGE_LIMIT_CONTINUE_PROMPT,
    USAGE_LIMIT_RESET_MARGIN_SECS, UsageSnapshot, UsageWindow,
};
use jiff::civil::Date;
use jiff::tz::TimeZone;

use super::{
    MAX_WAIT_SLEEP_CHUNK, arm_session_usage_limit_continue, earliest_usage_limit_send_at,
    next_sleep_duration, queue_due_usage_limit_continue,
};
use crate::agent_panel::AgentSessionState;
use crate::agent_registry::WorkspaceAgentRuntime;

fn make_session(local_id: u64, chat_id: &str) -> AgentSessionState {
    let mut session = AgentSessionState::new(
        local_id,
        chat_id.to_owned(),
        PathBuf::from("/workspace"),
        ProviderId::Claude,
        None,
        None,
        String::from("Chat"),
    );
    session.run_state = AgentRunState::Idle;
    session
}

#[test]
fn arms_from_snapshot_or_text_and_queues_plain_continue_ahead_of_queued_prompts()
-> Result<(), Box<dyn Error>> {
    let now = Date::new(2026, 12, 11)?
        .at(11, 0, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)?;
    let now_secs = u64::try_from(now.timestamp().as_second())?;
    let reset_secs = now_secs + 600;

    let mut session = make_session(1, "claude-1");
    session.usage = UsageSnapshot {
        quota_windows: vec![UsageWindow {
            label: String::from("5h"),
            used_percent: 100.0,
            reset_at: Some(reset_secs.to_string()),
        }],
        ..UsageSnapshot::default()
    };
    session.run_state = AgentRunState::Error;
    session
        .prompt_queue
        .enqueue(String::from("Follow up later"), Vec::new());

    let armed = arm_session_usage_limit_continue(
        &mut session,
        true,
        Some("You've hit your usage limit."),
        &now,
    );
    let expected_send =
        UNIX_EPOCH + Duration::from_secs(reset_secs + USAGE_LIMIT_RESET_MARGIN_SECS);
    assert_eq!(
        armed.as_ref().map(|p| (p.send_at, p.source)),
        Some((expected_send, ResetTimeSource::UsageSnapshot))
    );
    assert_eq!(
        session.activity(&session.step(), SystemTime::now()),
        Activity::WaitingForLimit
    );

    // Before send_at: does not fire.
    let before = expected_send - Duration::from_secs(1);
    assert!(!queue_due_usage_limit_continue(&mut session, before));
    assert!(session.usage_limit_continue.is_some());

    // At send_at while rewinding: defers.
    session.rewinding = true;
    assert!(!queue_due_usage_limit_continue(&mut session, expected_send));
    session.rewinding = false;

    // At send_at: clears pending state and puts plain `continue` at the front of the queue.
    assert!(queue_due_usage_limit_continue(&mut session, expected_send));
    assert!(session.usage_limit_continue.is_none());
    let queued: Vec<&str> = session
        .prompt_queue
        .iter()
        .map(|item| item.text.as_str())
        .collect();
    assert_eq!(queued, [USAGE_LIMIT_CONTINUE_PROMPT, "Follow up later"]);
    assert!(!queue_due_usage_limit_continue(&mut session, expected_send));
    Ok(())
}

#[test]
fn completed_turn_arms_on_standalone_claude_notice_only() -> Result<(), Box<dyn Error>> {
    let now = Date::new(2026, 12, 11)?
        .at(11, 0, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)?;

    let mut session = make_session(1, "claude-1");
    session.push_message(
        ChatMessageRole::Assistant,
        String::from("You've hit your limit · resets 5pm (UTC)"),
        Vec::new(),
        false,
    );
    let armed = arm_session_usage_limit_continue(&mut session, true, None, &now);
    assert!(armed.is_some());

    // Ephemeral sessions never arm.
    let mut ephemeral = make_session(2, "ephemeral-1");
    ephemeral.ephemeral = true;
    ephemeral.push_message(
        ChatMessageRole::Assistant,
        String::from("You've hit your limit · resets 5pm (UTC)"),
        Vec::new(),
        false,
    );
    assert!(arm_session_usage_limit_continue(&mut ephemeral, true, None, &now).is_none());

    // Disabled setting never arms.
    let mut disabled = make_session(3, "claude-3");
    disabled.push_message(
        ChatMessageRole::Assistant,
        String::from("You've hit your limit · resets 5pm (UTC)"),
        Vec::new(),
        false,
    );
    assert!(arm_session_usage_limit_continue(&mut disabled, false, None, &now).is_none());
    Ok(())
}

#[test]
fn runtime_keeps_workspace_alive_while_waiting_on_usage_limit() -> Result<(), Box<dyn Error>> {
    let now = Date::new(2026, 12, 11)?
        .at(11, 0, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)?;

    let mut rt = WorkspaceAgentRuntime::new(std::path::Path::new("/tmp/project"), false);
    rt.load_state = crate::agent_registry::StoreLoadState::Loaded;
    let mut session = make_session(1, "codex-1");
    session.mark_parked();
    rt.sessions.push(session);
    assert!(rt.should_evict(SystemTime::now()));
    assert!(!rt.shows_without_window(SystemTime::now()));

    if let Some(s) = rt.sessions.first_mut() {
        let armed = arm_session_usage_limit_continue(
            s,
            true,
            Some("Rate limit reached. Try again in 30 minutes."),
            &now,
        );
        assert!(armed.is_some());
    }
    assert!(rt.has_usage_limit_continues());
    assert!(!rt.should_evict(SystemTime::now()));
    assert!(rt.shows_without_window(SystemTime::now()));
    assert!(earliest_usage_limit_send_at([&rt]).is_some());

    // Cancelling allows eviction again.
    if let Some(s) = rt.sessions.first_mut() {
        s.usage_limit_continue = None;
    }
    assert!(!rt.has_usage_limit_continues());
    assert!(rt.should_evict(SystemTime::now()));
    assert!(!rt.shows_without_window(SystemTime::now()));
    assert!(earliest_usage_limit_send_at([&rt]).is_none());
    Ok(())
}

#[test]
fn sleep_duration_caps_long_waits_and_returns_exact_short_waits() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000);
    assert_eq!(
        next_sleep_duration(now + Duration::from_secs(12), now),
        Duration::from_secs(12)
    );
    assert_eq!(
        next_sleep_duration(now + Duration::from_secs(7_200), now),
        MAX_WAIT_SLEEP_CHUNK
    );
    assert_eq!(
        next_sleep_duration(now - Duration::from_secs(5), now),
        Duration::ZERO
    );
}

#[test]
fn does_not_reuse_earlier_turn_assistant_notice_after_new_user_prompt() -> Result<(), Box<dyn Error>>
{
    let now = Date::new(2026, 12, 11)?
        .at(11, 0, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)?;

    let mut session = make_session(1, "claude-1");
    // Earlier turn hit a usage limit with a reset time.
    session.push_message(
        ChatMessageRole::Assistant,
        String::from("You've hit your limit · resets 5pm (UTC)"),
        Vec::new(),
        false,
    );
    // Later turn started by the user produced no assistant reply yet.
    session.push_message(
        ChatMessageRole::User,
        String::from("Try something else"),
        Vec::new(),
        false,
    );

    // Completed check must not scan past the new user message.
    assert!(arm_session_usage_limit_continue(&mut session, true, None, &now).is_none());
    // Usage-limit error without its own reset time must not borrow the old turn's reset time.
    assert!(
        arm_session_usage_limit_continue(
            &mut session,
            true,
            Some("HTTP 429 Too Many Requests"),
            &now,
        )
        .is_none()
    );
    Ok(())
}
