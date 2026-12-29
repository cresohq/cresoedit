use std::time::{Duration, Instant};

use creso_agents::{
    AccountProfile, AccountQuota, AgentProfilesConfig, ProviderId, UsageSnapshot, UsageWindow,
};
use creso_remote::UsageProblem;

use super::{AccountReads, ReadResult, account_dto, is_signed_out, usage_accounts};

fn profile(provider: ProviderId, id: &str) -> AccountProfile {
    AccountProfile {
        id: id.to_owned(),
        provider,
        label: id.to_owned(),
        account_hint: Some(String::from("dev@example.com")),
        config_dir: None,
        is_default: false,
        use_api_key: false,
        ollama: None,
        custom_server: None,
    }
}

fn windows() -> Vec<UsageWindow> {
    vec![UsageWindow {
        label: String::from("5h Window"),
        used_percent: 80.0,
        reset_at: Some(String::from("2000")),
    }]
}

#[test]
fn accounts_are_grouped_and_skip_api_keys_and_unusable_providers() {
    let mut profiles = AgentProfilesConfig::default();
    let mut key = profile(ProviderId::Claude, "key");
    key.use_api_key = true;
    profiles.profiles = vec![
        profile(ProviderId::Codex, "codex-1"),
        profile(ProviderId::Claude, "claude-1"),
        key,
        profile(ProviderId::Codex, "codex-2"),
        profile(ProviderId::Pi, "pi"),
        profile(ProviderId::Cursor, "cursor"),
        profile(ProviderId::Grok, "grok"),
    ];
    profiles.set_provider_enabled(ProviderId::Grok, false);
    let listed = usage_accounts(&profiles, |provider| provider != ProviderId::Cursor);
    let mut ids: Vec<&str> = listed.iter().map(|profile| profile.id.as_str()).collect();
    let codex: Vec<usize> = (0..ids.len())
        .filter(|&index| ids.get(index).is_some_and(|id| id.starts_with("codex")))
        .collect();
    assert!(matches!(codex.as_slice(), [a, b] if a + 1 == *b));
    ids.sort_unstable();
    assert_eq!(ids, ["claude-1", "codex-1", "codex-2"]);
}

#[test]
fn reads_are_reused_and_refresh_keeps_a_minimum_interval() {
    let start = Instant::now();
    let mut reads = AccountReads::default();
    assert!(reads.is_due(false, start));
    reads.loading = true;
    assert!(!reads.is_due(true, start));
    reads.finish(ReadResult::Failed, start);
    let after = |secs| start + Duration::from_secs(secs);
    assert!(!reads.is_due(true, after(2)));
    assert!(reads.is_due(true, after(3)));
    assert!(!reads.is_due(false, after(59)));
    assert!(reads.is_due(false, after(60)));
}

#[test]
fn a_failed_codex_read_keeps_the_last_values_with_their_age() {
    let start = Instant::now();
    let mut reads = AccountReads::default();
    let usage = UsageSnapshot {
        quota_windows: windows(),
        ..UsageSnapshot::default()
    };
    reads.finish(ReadResult::Codex(usage), start);
    let later = start + Duration::from_secs(120);
    reads.finish(ReadResult::Failed, later);
    let quota = reads.codex_quota(later);
    let dto = account_dto(&profile(ProviderId::Codex, "a"), Some(&reads), quota, 1000);
    assert_eq!((dto.age_secs, dto.problem), (Some(120), None));
    assert_eq!(dto.limits.first().map(|l| l.resets_at), Some(Some(2000)));
}

#[test]
fn signing_out_drops_the_last_values() {
    let now = Instant::now();
    let mut reads = AccountReads::default();
    let usage = UsageSnapshot {
        quota_windows: windows(),
        ..UsageSnapshot::default()
    };
    reads.finish(ReadResult::Codex(usage), now);
    reads.finish(ReadResult::SignedOut, now);
    let quota = reads.codex_quota(now);
    let dto = account_dto(&profile(ProviderId::Codex, "a"), Some(&reads), quota, 1000);
    assert_eq!(dto.limits, []);
    assert_eq!(dto.problem, Some(UsageProblem::NotSignedIn));
}

#[test]
fn accounts_without_values_say_why() {
    let account = profile(ProviderId::Codex, "a");
    let mut reads = AccountReads {
        loading: true,
        ..AccountReads::default()
    };
    let dto = account_dto(&account, Some(&reads), None, 0);
    assert!(dto.refreshing && dto.problem.is_none());
    reads.finish(ReadResult::SignedOut, Instant::now());
    let dto = account_dto(&account, Some(&reads), None, 0);
    assert_eq!(dto.problem, Some(UsageProblem::NotSignedIn));
    reads.finish(ReadResult::Cached, Instant::now());
    let dto = account_dto(&account, Some(&reads), None, 0);
    assert_eq!(dto.problem, Some(UsageProblem::NoData));
}

#[test]
fn an_elapsed_window_is_not_shown_with_its_old_percentage() {
    let quota = AccountQuota {
        windows: windows(),
        plan_label: Some(String::from("Pro")),
        age: Duration::from_secs(10),
    };
    let dto = account_dto(&profile(ProviderId::Claude, "a"), None, Some(quota), 2000);
    assert_eq!(dto.plan_label.as_deref(), Some("Pro"));
    let shown = dto
        .limits
        .first()
        .map(|l| (l.used_percent.round(), l.resets_at));
    assert_eq!(shown, Some((0.0, None)));
}

#[test]
fn sign_in_errors_are_recognized() {
    assert!(is_signed_out(
        "codex account authentication required to read rate limits"
    ));
    assert!(!is_signed_out("request timed out"));
}
