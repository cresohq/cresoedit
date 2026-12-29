use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use creso_agents::{
    AccountProfile, AgentProfilesConfig, PendingUsageLimitContinue, ProviderId, ResetTimeSource,
    UsageSnapshot, UsageWindow,
};
use creso_pilot::LimitKey;

use super::super::early_reset::{limit_lifted, waiting_codex_accounts};
use super::{LimitLift, LimitResetAccount, release_waits_on_account};
use crate::agent_panel::AgentSessionState;

fn profile(id: &str, provider: ProviderId) -> AccountProfile {
    AccountProfile {
        id: id.to_owned(),
        provider,
        label: id.to_owned(),
        account_hint: None,
        config_dir: None,
        is_default: id == "default",
        use_api_key: false,
        ollama: None,
        custom_server: None,
    }
}

fn profiles() -> AgentProfilesConfig {
    let mut config = AgentProfilesConfig::default();
    config.profiles = vec![
        profile("default", ProviderId::Codex),
        profile("work", ProviderId::Codex),
        profile("claude", ProviderId::Claude),
    ];
    config
        .active_profiles
        .insert(ProviderId::Codex, String::from("default"));
    config
}

fn session(
    local_id: u64,
    provider: ProviderId,
    profile_id: Option<&str>,
    waits_until: Option<SystemTime>,
) -> AgentSessionState {
    let mut session = AgentSessionState::new(
        local_id,
        format!("chat-{local_id}"),
        PathBuf::from("/workspace"),
        provider,
        None,
        None,
        String::from("Chat"),
    );
    session.profile_id = profile_id.map(str::to_owned);
    session.usage_limit_continue = waits_until.map(|send_at| PendingUsageLimitContinue {
        send_at,
        source: ResetTimeSource::UsageSnapshot,
    });
    session
}

fn codex(profile_id: &str) -> LimitResetAccount {
    LimitResetAccount {
        provider: ProviderId::Codex,
        profile_id: profile_id.to_owned(),
    }
}

#[test]
fn only_waiting_chats_on_the_reset_account_continue_now() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_hours(500_000);
    let later = now + Duration::from_secs(3_600);
    let mut sessions = [
        session(1, ProviderId::Codex, Some("work"), Some(later)),
        session(2, ProviderId::Codex, Some("default"), Some(later)),
        // No stored profile: the chat runs on the active one ("default").
        session(3, ProviderId::Codex, None, Some(later)),
        session(4, ProviderId::Claude, Some("claude"), Some(later)),
        session(5, ProviderId::Codex, Some("work"), None),
        // Its profile was deleted: it is not on any account that could be reset.
        session(6, ProviderId::Codex, Some("gone"), Some(later)),
    ];
    let config = profiles();

    assert_eq!(
        release_waits_on_account(
            sessions.iter_mut(),
            &codex("work"),
            LimitLift::Redeemed,
            &config,
            now
        ),
        1
    );
    let send_at: Vec<Option<SystemTime>> = sessions
        .iter()
        .map(|s| s.usage_limit_continue.as_ref().map(|p| p.send_at))
        .collect();
    assert_eq!(
        send_at,
        [
            Some(now),
            Some(later),
            Some(later),
            Some(later),
            None,
            Some(later)
        ]
    );

    assert_eq!(
        release_waits_on_account(
            sessions.iter_mut(),
            &codex("default"),
            LimitLift::Redeemed,
            &config,
            now
        ),
        2
    );
    // A wait that is already due keeps its earlier time.
    let earlier = now - Duration::from_secs(5);
    let mut due = [session(7, ProviderId::Codex, Some("work"), Some(earlier))];
    release_waits_on_account(
        due.iter_mut(),
        &codex("work"),
        LimitLift::Early,
        &config,
        now,
    );
    assert_eq!(
        due.first()
            .and_then(|s| s.usage_limit_continue.as_ref())
            .map(|p| p.send_at),
        Some(earlier)
    );
}

#[test]
fn early_checks_cover_waiting_codex_chats_and_pilot_runs() {
    let later = SystemTime::UNIX_EPOCH + Duration::from_secs(1_900_000_000);
    let sessions = [
        session(1, ProviderId::Codex, Some("work"), Some(later)),
        session(2, ProviderId::Codex, Some("work"), None),
        session(3, ProviderId::Claude, Some("claude"), Some(later)),
    ];
    let config = profiles();
    let no_runs: [LimitKey; 0] = [];
    let accounts: Vec<String> = waiting_codex_accounts(sessions.iter(), no_runs.iter(), &config)
        .into_iter()
        .collect();
    assert_eq!(accounts, ["work"]);

    let runs = [
        LimitKey {
            provider: ProviderId::Codex,
            profile_id: None,
        },
        LimitKey {
            provider: ProviderId::Claude,
            profile_id: Some(String::from("claude")),
        },
    ];
    let accounts: Vec<String> =
        waiting_codex_accounts(sessions.iter().skip(1), runs.iter(), &config)
            .into_iter()
            .collect();
    assert_eq!(accounts, ["default"]);
    assert!(waiting_codex_accounts(sessions.iter().skip(1), no_runs.iter(), &config).is_empty());
}

#[test]
fn a_limit_counts_as_lifted_only_when_no_window_is_full() {
    let window = |used_percent: f32| UsageWindow {
        label: String::from("5h"),
        used_percent,
        reset_at: None,
    };
    let usage = |windows: Vec<UsageWindow>| UsageSnapshot {
        quota_windows: windows,
        ..UsageSnapshot::default()
    };
    assert!(limit_lifted(&usage(vec![window(3.0), window(40.0)])));
    assert!(!limit_lifted(&usage(vec![window(100.0), window(40.0)])));
    // Nothing read: unknown, so nothing continues early.
    assert!(!limit_lifted(&usage(Vec::new())));
}

#[test]
fn an_early_lift_releases_only_waits_seen_in_the_quota_windows() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_hours(500_000);
    let later = now + Duration::from_secs(3_600);
    let mut from_text = session(1, ProviderId::Codex, Some("work"), Some(later));
    if let Some(pending) = from_text.usage_limit_continue.as_mut() {
        pending.source = ResetTimeSource::MessageText;
    }
    let mut sessions = [
        from_text,
        session(2, ProviderId::Codex, Some("work"), Some(later)),
    ];
    let config = profiles();
    let no_runs: [LimitKey; 0] = [];
    assert_eq!(
        waiting_codex_accounts(sessions.iter().take(1), no_runs.iter(), &config).len(),
        0
    );
    assert_eq!(
        release_waits_on_account(
            sessions.iter_mut(),
            &codex("work"),
            LimitLift::Early,
            &config,
            now
        ),
        1
    );
    assert_eq!(
        release_waits_on_account(
            sessions.iter_mut(),
            &codex("work"),
            LimitLift::Redeemed,
            &config,
            now
        ),
        2
    );
}
