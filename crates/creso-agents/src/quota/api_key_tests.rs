use std::path::PathBuf;
use std::time::Instant;

use super::cache::{ProbeOutcome, QuotaReport};
use super::{
    QuotaProbeSpec, apply_cached_quota_report, cache_key_for, global_cache, probe_provider_quota,
};
use crate::{AccountProfile, ProviderId, UsageSnapshot};

#[test]
fn api_key_chats_skip_subscription_quota() {
    let profile = |use_api_key| AccountProfile {
        id: String::from("claude-api-key-quota"),
        provider: ProviderId::Claude,
        label: String::from("API"),
        account_hint: None,
        config_dir: Some(PathBuf::from("/tmp/creso-claude-api-key-quota")),
        is_default: false,
        use_api_key,
        ollama: None,
        custom_server: None,
    };
    let spec = |use_api_key| QuotaProbeSpec {
        provider: ProviderId::Claude,
        binary: PathBuf::new(),
        profile: Some(profile(use_api_key)),
        extra_env: Vec::new(),
    };
    assert!(spec(true).is_disabled());
    assert!(!spec(false).is_disabled());
    assert!(probe_provider_quota(&spec(true), true).is_none());

    let key = cache_key_for(ProviderId::Claude, Some(&profile(false)));
    let report = QuotaReport {
        plan_label: Some(String::from("Max")),
        ..QuotaReport::default()
    };
    let cache = global_cache();
    let _ = cache.begin(&key, true, Instant::now());
    let _ = cache.finish(&key, ProbeOutcome::Success(report), Instant::now());
    let mut usage = UsageSnapshot::default();
    apply_cached_quota_report(ProviderId::Claude, Some(&profile(true)), &mut usage);
    assert_eq!(usage.plan_label, None);
    apply_cached_quota_report(ProviderId::Claude, Some(&profile(false)), &mut usage);
    assert_eq!(usage.plan_label.as_deref(), Some("Max"));
}

#[test]
fn ollama_chats_skip_quota_probes_and_cached_windows() {
    let mut config = crate::AgentProfilesConfig::default();
    config.set_ollama_enabled(true);
    for provider in crate::ollama::OLLAMA_PROVIDERS {
        let profile = config
            .profile_by_id(&crate::ollama_profile_id(provider))
            .cloned();
        let spec = QuotaProbeSpec {
            provider,
            binary: PathBuf::new(),
            profile: profile.clone(),
            extra_env: Vec::new(),
        };
        assert!(spec.is_disabled());
        assert!(probe_provider_quota(&spec, true).is_none());
        let mut usage = UsageSnapshot::default();
        assert_eq!(
            apply_cached_quota_report(provider, profile.as_ref(), &mut usage),
            None
        );
        assert!(usage.quota_windows.is_empty() && usage.plan_label.is_none());
    }
}
