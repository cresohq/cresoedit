use std::error::Error;
use std::path::PathBuf;

use creso_agents::creso_mcp::delegation::{AccountLimits, LimitAccount, ResolvedTarget};
use creso_agents::{AgentRunState, ChatMessageRole, ProviderId, UsageSnapshot, UsageWindow};
use jiff::ZonedDateTime;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use super::{SeenLimit, TargetProblems, probe_key, session_limit};
use crate::agent_panel::AgentSessionState;

fn session(provider: ProviderId) -> AgentSessionState {
    let mut session = AgentSessionState::new(
        1,
        String::from("chat-1"),
        PathBuf::from("/workspace"),
        provider,
        None,
        None,
        String::from("Chat"),
    );
    session.run_state = AgentRunState::Idle;
    session
}

fn noon() -> Result<ZonedDateTime, Box<dyn Error>> {
    Ok(Date::new(2026, 12, 20)?
        .at(12, 0, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)?)
}

#[test]
fn a_turn_error_with_a_reset_time_records_that_time() -> Result<(), Box<dyn Error>> {
    let now = noon()?;
    let session = session(ProviderId::Claude);
    let until = session_limit(
        &session,
        Some("You've hit your usage limit · resets 2:30pm (UTC)"),
        &now,
    );
    let reset = u64::try_from(now.timestamp().as_second())? + 9000;
    // The same reset the auto-continue uses (with its small safety margin).
    assert!(
        until
            .and_then(SeenLimit::until)
            .is_some_and(|t| (reset..reset + 120).contains(&t))
    );
    // A usage limit without a time is still recorded (with a guessed end).
    assert_eq!(
        session_limit(&session, Some("Usage limit reached."), &now),
        Some(SeenLimit::UnknownReset)
    );
    // Other errors and quiet turns are not.
    assert_eq!(
        session_limit(&session, Some("Network unreachable"), &now),
        None
    );
    assert_eq!(session_limit(&session, None, &now), None);
    Ok(())
}

#[test]
fn a_notice_in_the_reply_or_a_full_codex_window_counts() -> Result<(), Box<dyn Error>> {
    let now = noon()?;
    let mut claude = session(ProviderId::Claude);
    claude.push_message(
        ChatMessageRole::User,
        String::from("review"),
        Vec::new(),
        false,
    );
    claude.push_message(
        ChatMessageRole::Assistant,
        String::from("Claude AI usage limit reached."),
        Vec::new(),
        false,
    );
    assert!(session_limit(&claude, None, &now).is_some());

    let mut codex = session(ProviderId::Codex);
    let reset = u64::try_from(now.timestamp().as_second())? + 600;
    codex.usage = UsageSnapshot {
        quota_windows: vec![UsageWindow {
            label: String::from("5h"),
            used_percent: 100.0,
            reset_at: Some(reset.to_string()),
        }],
        ..UsageSnapshot::default()
    };
    assert_eq!(
        session_limit(&codex, None, &now),
        Some(SeenLimit::Until(reset))
    );
    Ok(())
}

#[test]
fn problems_prefer_a_recent_probe_over_the_usage_limit() {
    let target = ResolvedTarget {
        id: String::from("codex"),
        provider: ProviderId::Codex,
        profile: None,
        model: None,
        roles: Vec::new(),
    };
    let mut limits = AccountLimits::default();
    limits.record(
        LimitAccount {
            provider: ProviderId::Codex,
            profile_id: None,
        },
        Some(9000),
        100,
    );
    let mut problems = TargetProblems {
        limits,
        probes: std::collections::BTreeMap::new(),
        now: 100,
        tz: TimeZone::UTC,
    };
    assert_eq!(
        problems.of(&target).as_deref(),
        Some("Usage limit, resets at 02:30")
    );
    problems
        .probes
        .insert(probe_key(&target), String::from("Signed out."));
    assert_eq!(problems.of(&target).as_deref(), Some("Signed out."));
    assert_eq!(
        problems.limit(&target).as_deref(),
        Some("Usage limit, resets at 02:30")
    );
}
