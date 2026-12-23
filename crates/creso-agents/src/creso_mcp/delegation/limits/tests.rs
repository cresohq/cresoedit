use super::*;
use crate::AccountProfile;

fn target(provider: ProviderId, profile: Option<&str>) -> ResolvedTarget {
    ResolvedTarget {
        id: provider.as_str().to_owned(),
        provider,
        profile: profile.map(|id| profile_for(provider, id)),
        model: None,
        roles: Vec::new(),
    }
}

fn profile_for(provider: ProviderId, id: &str) -> AccountProfile {
    AccountProfile {
        id: id.to_owned(),
        provider,
        label: id.to_owned(),
        account_hint: None,
        config_dir: None,
        is_default: false,
        use_api_key: false,
        ollama: None,
        custom_server: None,
    }
}

fn account(provider: ProviderId, profile: Option<&str>) -> LimitAccount {
    LimitAccount {
        provider,
        profile_id: profile.map(str::to_owned),
    }
}

#[test]
fn records_known_reset_and_reports_time() {
    let mut limits = AccountLimits::default();
    // 2026-12-20 12:00 UTC.
    let now = 1_797_768_000;
    limits.record(
        account(ProviderId::Codex, Some("work")),
        Some(now + 9000),
        now,
    );
    let codex = target(ProviderId::Codex, Some("work"));
    assert_eq!(
        limits.problem(&codex, now, &TimeZone::UTC).as_deref(),
        Some("Usage limit, resets at 14:30")
    );
    assert!(limits.limit_of(&codex, now + 9000).is_none());
    assert!(
        limits
            .limit_of(&target(ProviderId::Codex, Some("home")), now)
            .is_none()
    );
    let tomorrow = limits_problem_for(now + 86_400, now);
    assert_eq!(tomorrow, "Usage limit, resets at Dec 21 12:00");
}

fn limits_problem_for(until: u64, now: u64) -> String {
    limit_problem(LimitEnd { until, known: true }, now, &TimeZone::UTC)
}

#[test]
fn unknown_reset_is_a_guess_that_a_known_time_replaces() {
    let mut limits = AccountLimits::default();
    let now = 1_000;
    let claude = account(ProviderId::Claude, None);
    limits.record(claude.clone(), None, now);
    let target = target(ProviderId::Claude, None);
    assert_eq!(
        limits.limit_of(&target, now),
        Some(LimitEnd {
            until: now + UNKNOWN_RESET_SECS,
            known: false
        })
    );
    limits.record(claude.clone(), Some(now + 60), now);
    assert_eq!(
        limits.limit_of(&target, now).map(|e| e.until),
        Some(now + 60)
    );
    // A later guess does not replace the known time.
    limits.record(claude, None, now);
    assert_eq!(
        limits.limit_of(&target, now).map(|e| e.until),
        Some(now + 60)
    );
    assert!(limits.clear(ProviderId::Claude, None));
    assert!(limits.is_empty());
}

#[test]
fn api_key_targets_have_no_account_limit() {
    let mut keyed = target(ProviderId::Claude, Some("key"));
    if let Some(profile) = keyed.profile.as_mut() {
        profile.use_api_key = true;
    }
    assert!(LimitAccount::of_target(&keyed).is_none());
    let mut limits = AccountLimits::default();
    limits.record(account(ProviderId::Claude, Some("key")), Some(500), 100);
    assert!(limits.limit_of(&keyed, 100).is_none());
    limits.prune(600);
    assert!(limits.is_empty());
}
