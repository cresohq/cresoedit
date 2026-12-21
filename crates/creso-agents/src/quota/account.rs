//! Account-level quota reads for views that list accounts without a chat (the Remote
//! Companion's Usage view). They share the process-wide cache with the chats.

use std::thread;
use std::time::{Duration, Instant};

use super::cache::{CacheKey, QuotaCache, global_cache};
use super::{QuotaProbeSpec, cache_key_for, probe_provider_quota_in};
use crate::{AccountProfile, ProviderId, UsageWindow};

/// How long a read waits for a probe of the same account that a chat already started.
const JOIN_TIMEOUT: Duration = Duration::from_secs(10);
const JOIN_POLL: Duration = Duration::from_millis(100);

/// Last known quota of one account.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountQuota {
    /// Limit windows (elapsed ones are reset to 0%).
    pub windows: Vec<UsageWindow>,
    /// Subscription plan, when the provider reports it.
    pub plan_label: Option<String>,
    /// Time since the values were read.
    pub age: Duration,
}

/// The last known quota of `profile`'s account without any I/O. Always `None` for Codex, whose
/// limits come from its app server (see [`crate::read_codex_rate_limits`]).
pub fn cached_account_quota(
    provider: ProviderId,
    profile: Option<&AccountProfile>,
) -> Option<AccountQuota> {
    cached_in(
        global_cache(),
        &cache_key_for(provider, profile),
        Instant::now(),
    )
}

/// Reads the account's quota into the cache [`cached_account_quota`] answers from.
///
/// Blocks: call it off the UI thread. `force` skips the 60 s reuse but keeps the minimum interval and an HTTP
/// 429 backoff. A probe that already runs for the account is waited for instead of repeated.
pub fn read_account_quota(spec: &QuotaProbeSpec, force: bool) {
    let cache = global_cache();
    let _ = probe_provider_quota_in(cache, spec, force, Instant::now());
    let key = spec.cache_key();
    let started = Instant::now();
    while cache.is_probing(&key) && started.elapsed() < JOIN_TIMEOUT {
        thread::sleep(JOIN_POLL);
    }
}

fn cached_in(cache: &QuotaCache, key: &CacheKey, now: Instant) -> Option<AccountQuota> {
    let report = cache.peek(key)?;
    Some(AccountQuota {
        windows: report.windows,
        plan_label: report.plan_label,
        age: cache.age(key, now)?,
    })
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::cached_in;
    use crate::quota::cache::{CacheDecision, CacheKey, ProbeOutcome, QuotaCache, QuotaReport};
    use crate::{ProviderId, UsageWindow};

    #[test]
    fn a_failed_refresh_keeps_the_values_and_their_age() {
        let cache = QuotaCache::default();
        let key = CacheKey {
            provider: ProviderId::Claude,
            scope: String::from("default"),
        };
        let start = Instant::now();
        assert_eq!(cached_in(&cache, &key, start), None);

        assert_eq!(cache.begin(&key, false, start), CacheDecision::Probe);
        assert!(cache.is_probing(&key));
        let report = QuotaReport {
            windows: vec![UsageWindow {
                label: String::from("5h Window"),
                used_percent: 42.0,
                reset_at: Some(String::from("4102444800")),
            }],
            plan_label: Some(String::from("Max 5x")),
            account_label: None,
        };
        cache.finish(&key, ProbeOutcome::Success(report.clone()), start);
        assert!(!cache.is_probing(&key));

        let later = start + Duration::from_secs(90);
        assert_eq!(cache.begin(&key, true, later), CacheDecision::Probe);
        cache.finish(&key, ProbeOutcome::Unavailable, later);
        let quota = cached_in(&cache, &key, later);
        assert_eq!(quota.as_ref().map(|q| q.age), Some(Duration::from_secs(90)));
        assert_eq!(quota.map(|q| q.windows), Some(report.windows));
    }
}
