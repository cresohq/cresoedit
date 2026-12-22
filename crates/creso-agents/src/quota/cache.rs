use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::{ProviderId, UsageWindow};

/// Cached quota report for a single provider account.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct QuotaReport {
    pub(crate) windows: Vec<UsageWindow>,
    pub(crate) plan_label: Option<String>,
    pub(crate) account_label: Option<String>,
}

/// Outcome of a single live quota probe attempt.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ProbeOutcome {
    /// Fresh quota snapshot received from the CLI or API.
    Success(QuotaReport),
    /// Account has no metered quota plan (e.g., pay-as-you-go); avoid re-probing frequently.
    NoPlan,
    /// Endpoint returned HTTP 429; honor the requested backoff window.
    RateLimited { retry_after_secs: Option<u64> },
    /// Transient error, expired token, or missing credentials; keep the last known report.
    Unavailable,
}

impl ProbeOutcome {
    pub(crate) const fn as_str(&self) -> &'static str {
        match self {
            Self::Success(_) => "success",
            Self::NoPlan => "no_plan",
            Self::RateLimited { .. } => "rate_limited",
            Self::Unavailable => "unavailable",
        }
    }
}

const AUTO_CACHE_TTL: Duration = Duration::from_secs(60);
const FORCE_MIN_INTERVAL: Duration = Duration::from_secs(3);
const NO_PLAN_COOLDOWN: Duration = Duration::from_secs(3600);
const UNAVAILABLE_COOLDOWN: Duration = Duration::from_secs(15);
const DEFAULT_RATE_LIMIT_BACKOFF: u64 = 120;
const MIN_RATE_LIMIT_BACKOFF: u64 = 10;
const MAX_RATE_LIMIT_BACKOFF: u64 = 900;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct CacheKey {
    pub(crate) provider: ProviderId,
    pub(crate) scope: String,
}

#[derive(Debug, Default)]
struct CacheEntry {
    last_good: Option<QuotaReport>,
    fetched_at: Option<Instant>,
    backoff_until: Option<Instant>,
    backoff_bypassable: bool,
    in_flight: bool,
}

#[derive(Debug, Default)]
pub(crate) struct QuotaCache {
    entries: Mutex<HashMap<CacheKey, CacheEntry>>,
}

static GLOBAL_CACHE: LazyLock<QuotaCache> = LazyLock::new(QuotaCache::default);

pub(crate) fn global_cache() -> &'static QuotaCache {
    &GLOBAL_CACHE
}

/// Decision returned before launching a network or subprocess probe.
#[derive(Debug, PartialEq)]
pub(crate) enum CacheDecision {
    /// Reuse this cached report without probing.
    UseCached(Option<QuotaReport>),
    /// Caller owns the in-flight slot and must call [`QuotaCache::finish`].
    Probe,
}

impl QuotaCache {
    /// Returns the last known report for `key` without probing, resetting elapsed windows.
    pub(crate) fn peek(&self, key: &CacheKey) -> Option<QuotaReport> {
        self.entries
            .lock()
            .ok()?
            .get(key)?
            .last_good
            .as_ref()
            .map(open_report)
    }

    /// How long ago the last known report for `key` was fetched.
    pub(crate) fn age(&self, key: &CacheKey, now: Instant) -> Option<Duration> {
        let fetched_at = self.entries.lock().ok()?.get(key)?.fetched_at?;
        Some(now.saturating_duration_since(fetched_at))
    }

    /// Whether a probe of `key` runs right now.
    pub(crate) fn is_probing(&self, key: &CacheKey) -> bool {
        self.entries
            .lock()
            .is_ok_and(|entries| entries.get(key).is_some_and(|entry| entry.in_flight))
    }

    /// Checks whether a cached answer should be reused or claims the in-flight probe slot.
    pub(crate) fn begin(&self, key: &CacheKey, force: bool, now: Instant) -> CacheDecision {
        let Ok(mut guard) = self.entries.lock() else {
            return CacheDecision::Probe;
        };
        let entry = guard.entry(key.clone()).or_default();

        if entry.in_flight {
            return CacheDecision::UseCached(entry.last_good.as_ref().map(open_report));
        }

        if let Some(until) = entry.backoff_until
            && now < until
            && (!force || !entry.backoff_bypassable)
        {
            return CacheDecision::UseCached(entry.last_good.as_ref().map(open_report));
        }

        if let Some(fetched_at) = entry.fetched_at {
            let min_age = if force {
                FORCE_MIN_INTERVAL
            } else {
                AUTO_CACHE_TTL
            };
            if now.saturating_duration_since(fetched_at) < min_age {
                return CacheDecision::UseCached(entry.last_good.as_ref().map(open_report));
            }
        }

        entry.in_flight = true;
        CacheDecision::Probe
    }

    /// Records a probe outcome, releases the in-flight slot, and returns the report to emit.
    pub(crate) fn finish(
        &self,
        key: &CacheKey,
        outcome: ProbeOutcome,
        now: Instant,
    ) -> Option<QuotaReport> {
        let Ok(mut guard) = self.entries.lock() else {
            return match outcome {
                ProbeOutcome::Success(report) => Some(report),
                _ => None,
            };
        };
        let entry = guard.entry(key.clone()).or_default();
        entry.in_flight = false;

        match outcome {
            ProbeOutcome::Success(report) => {
                entry.last_good = Some(report.clone());
                entry.fetched_at = Some(now);
                entry.backoff_until = None;
                entry.backoff_bypassable = true;
                Some(report)
            }
            ProbeOutcome::NoPlan => {
                entry.last_good = None;
                entry.fetched_at = None;
                entry.backoff_until = Some(now + NO_PLAN_COOLDOWN);
                entry.backoff_bypassable = true;
                None
            }
            ProbeOutcome::RateLimited { retry_after_secs } => {
                let secs = retry_after_secs
                    .unwrap_or(DEFAULT_RATE_LIMIT_BACKOFF)
                    .clamp(MIN_RATE_LIMIT_BACKOFF, MAX_RATE_LIMIT_BACKOFF);
                entry.backoff_until = Some(now + Duration::from_secs(secs));
                entry.backoff_bypassable = false;
                entry.last_good.as_ref().map(open_report)
            }
            ProbeOutcome::Unavailable => {
                entry.backoff_until = Some(now + UNAVAILABLE_COOLDOWN);
                entry.backoff_bypassable = true;
                entry.last_good.as_ref().map(open_report)
            }
        }
    }
}

/// Resets any cached window whose reset timestamp has already elapsed back to `0%`.
pub(crate) fn open_report(report: &QuotaReport) -> QuotaReport {
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    open_report_at(report, now_secs)
}

pub(crate) fn open_report_at(report: &QuotaReport, now_secs: u64) -> QuotaReport {
    let mut opened = report.clone();
    for window in &mut opened.windows {
        if let Some(reset_secs) = window.reset_epoch_secs()
            && reset_secs <= now_secs
        {
            window.used_percent = 0.0;
            window.reset_at = None;
        }
    }
    opened
}
