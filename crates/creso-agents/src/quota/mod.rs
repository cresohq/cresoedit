//! Account-level quota & rate-limit probing for ACP providers.
//!
//! Codex reports its quota windows natively over its app-server RPC protocol. ACP does not carry
//! account rate-limit windows, so this module probes each supported ACP provider out-of-band on a
//! background thread with process-wide caching, concurrent deduplication, and HTTP 429 backoff.

mod account;
mod antigravity;
mod cache;
mod claude;
mod copilot;
mod cursor;
mod grok;
mod http;
mod opencode;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use async_channel::Sender;
use tracing::debug;

use crate::hub::SessionLaunchSpec;
use crate::{AccountProfile, AgentEvent, LocalSessionId, ProviderId, UsageSnapshot};

pub use account::{AccountQuota, cached_account_quota, read_account_quota};
use cache::{CacheDecision, CacheKey, ProbeOutcome, QuotaCache, QuotaReport, global_cache};

/// Environment variable that suppresses out-of-band quota probing (used by isolated mock tests).
pub(crate) const DISABLE_QUOTA_PROBE_ENV: &str = "CRESO_DISABLE_QUOTA_PROBE";

/// Owned subset of [`SessionLaunchSpec`] required to probe account quota off-thread.
#[derive(Debug, Clone)]
pub struct QuotaProbeSpec {
    /// Target agent provider.
    pub provider: ProviderId,
    /// Resolved provider CLI binary path (used by CLI-backed probes such as Antigravity).
    pub binary: PathBuf,
    /// Optional account profile whose config directory scopes credentials and cache keys.
    pub profile: Option<AccountProfile>,
    /// Extra environment variables forwarded when looking up config paths or credentials.
    pub extra_env: Vec<(String, String)>,
}

impl QuotaProbeSpec {
    pub(crate) fn from_launch(spec: &SessionLaunchSpec) -> Self {
        Self {
            provider: spec.provider,
            binary: spec.binary.clone(),
            profile: spec.profile.clone(),
            extra_env: spec.extra_env.clone(),
        }
    }

    /// The provider's folder with its sign-in: the profile's, the one named by the environment
    /// variable `var`, or `default` in the home folder.
    fn config_dir(&self, var: &str, default: &str) -> Option<PathBuf> {
        self.profile
            .as_ref()
            .and_then(|profile| profile.config_dir.clone())
            .or_else(|| http::env_var(&self.extra_env, var).map(PathBuf::from))
            .or_else(|| dirs::home_dir().map(|home| home.join(default)))
    }

    fn cache_key(&self) -> CacheKey {
        cache_key_for(self.provider, self.profile.as_ref())
    }

    /// Probing is off by request, and for API-key and Ollama chats: the probes read
    /// subscription limits.
    fn is_disabled(&self) -> bool {
        self.profile
            .as_ref()
            .is_some_and(AccountProfile::skips_account_usage)
            || http::env_var(&self.extra_env, DISABLE_QUOTA_PROBE_ENV)
                .is_some_and(|val| matches!(val.as_str(), "1" | "true" | "TRUE" | "yes"))
    }
}

fn cache_key_for(provider: ProviderId, profile: Option<&AccountProfile>) -> CacheKey {
    let scope = profile
        .and_then(|profile| profile.config_dir.as_ref())
        .map_or_else(|| String::from("default"), |dir| dir.display().to_string());
    CacheKey { provider, scope }
}

/// Applies the last known process-wide cached quota for `(provider, profile)` onto `usage`
/// without doing any I/O or network calls. Returns the cached account label, if any.
pub(crate) fn apply_cached_quota_report(
    provider: ProviderId,
    profile: Option<&AccountProfile>,
    usage: &mut UsageSnapshot,
) -> Option<String> {
    if !provider.supports_quota()
        || provider == ProviderId::Codex
        || profile.is_some_and(AccountProfile::skips_account_usage)
    {
        return None;
    }
    let report = global_cache().peek(&cache_key_for(provider, profile))?;
    if usage.quota_windows.is_empty() && !report.windows.is_empty() {
        usage.quota_windows = report.windows;
    }
    if usage.plan_label.is_none() {
        usage.plan_label = report.plan_label;
    }
    report.account_label
}

/// Runs a non-blocking out-of-band ACP quota probe for a parked or restored session (no live CLI).
pub(crate) fn probe_detached(
    local_id: LocalSessionId,
    spec: QuotaProbeSpec,
    base_usage: UsageSnapshot,
    event_tx: Sender<AgentEvent>,
    force: bool,
) {
    if !spec.provider.supports_quota() || spec.provider == ProviderId::Codex || spec.is_disabled() {
        return;
    }
    let thread_name = format!("creso-quota-{}-{local_id}", spec.provider.as_str());
    let spawned = thread::Builder::new().name(thread_name).spawn(move || {
        if let Some(report) = probe_provider_quota(&spec, force) {
            let usage = Mutex::new(base_usage);
            apply_report_and_emit(local_id, report, &usage, &event_tx, force);
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(local_id, %err, "Could not read an account's usage");
    }
}

/// Per-session handle for non-blocking ACP quota refreshes.
#[derive(Debug, Default)]
pub(crate) struct AcpQuotaRefresher {
    in_flight: Arc<AtomicBool>,
}

impl AcpQuotaRefresher {
    /// Spawns a non-blocking background quota refresh, or re-emits cached session usage when
    /// `force` is requested on a provider without quota support.
    ///
    /// Safe to call on connect, after turns, and on manual refresh: overlapping calls for the same
    /// session are coalesced, and concurrent sessions share the process-wide quota cache.
    pub(crate) fn refresh(
        &self,
        local_id: LocalSessionId,
        spec: &SessionLaunchSpec,
        usage: &Arc<Mutex<UsageSnapshot>>,
        event_tx: &Sender<AgentEvent>,
        force: bool,
    ) {
        if spec.oneshot_text || !spec.provider.supports_quota() {
            if force && let Ok(guard) = usage.lock() {
                let _ = event_tx.send_blocking(AgentEvent::UsageUpdated {
                    local_id,
                    usage: guard.clone(),
                });
            }
            return;
        }
        let probe_spec = QuotaProbeSpec::from_launch(spec);
        if probe_spec.is_disabled() {
            if force && let Ok(guard) = usage.lock() {
                let _ = event_tx.send_blocking(AgentEvent::UsageUpdated {
                    local_id,
                    usage: guard.clone(),
                });
            }
            return;
        }
        if self
            .in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }

        let usage = Arc::clone(usage);
        let thread_in_flight = Arc::clone(&self.in_flight);
        let event_tx = event_tx.clone();
        let thread_name = format!("creso-quota-{}-{local_id}", probe_spec.provider.as_str());

        let spawned = thread::Builder::new().name(thread_name).spawn(move || {
            let _in_flight_guard = InFlightFlagGuard(thread_in_flight);
            let report = probe_provider_quota(&probe_spec, force);
            if let Some(report) = report {
                apply_report_and_emit(local_id, report, &usage, &event_tx, force);
            } else if force && let Ok(guard) = usage.lock() {
                let _ = event_tx.send_blocking(AgentEvent::UsageUpdated {
                    local_id,
                    usage: guard.clone(),
                });
            }
        });

        if let Err(err) = spawned {
            tracing::warn!(local_id, %err, "Could not refresh an account's usage");
            self.in_flight.store(false, Ordering::Release);
        }
    }
}

struct InFlightFlagGuard(Arc<AtomicBool>);

impl Drop for InFlightFlagGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct CacheProbeGuard<'a> {
    cache: &'a QuotaCache,
    key: &'a CacheKey,
    finished: bool,
}

impl<'a> CacheProbeGuard<'a> {
    const fn new(cache: &'a QuotaCache, key: &'a CacheKey) -> Self {
        Self {
            cache,
            key,
            finished: false,
        }
    }

    fn finish(mut self, outcome: ProbeOutcome, now: Instant) -> Option<QuotaReport> {
        self.finished = true;
        self.cache.finish(self.key, outcome, now)
    }
}

impl Drop for CacheProbeGuard<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self
                .cache
                .finish(self.key, ProbeOutcome::Unavailable, Instant::now());
        }
    }
}

/// Fetches (or returns cached) account quota for any supported ACP provider.
pub(crate) fn probe_provider_quota(spec: &QuotaProbeSpec, force: bool) -> Option<QuotaReport> {
    probe_provider_quota_in(global_cache(), spec, force, Instant::now())
}

fn probe_provider_quota_in(
    cache: &QuotaCache,
    spec: &QuotaProbeSpec,
    force: bool,
    now: Instant,
) -> Option<QuotaReport> {
    if !spec.provider.supports_quota() || spec.is_disabled() {
        return None;
    }
    let key = spec.cache_key();
    match cache.begin(&key, force, now) {
        CacheDecision::UseCached(cached) => cached,
        CacheDecision::Probe => {
            let guard = CacheProbeGuard::new(cache, &key);
            let outcome = run_provider_probe(spec);
            debug!(
                provider = spec.provider.as_str(),
                force,
                outcome = outcome.as_str(),
                succeeded = matches!(outcome, ProbeOutcome::Success(_)),
                "Finished ACP quota probe"
            );
            guard.finish(outcome, now.max(Instant::now()))
        }
    }
}

fn run_provider_probe(spec: &QuotaProbeSpec) -> ProbeOutcome {
    match spec.provider {
        ProviderId::Antigravity => antigravity::probe(spec),
        ProviderId::Claude => claude::probe(spec),
        ProviderId::Cursor => cursor::probe(spec),
        ProviderId::Copilot => copilot::probe(spec),
        ProviderId::Grok => grok::probe(spec),
        ProviderId::OpenCode => opencode::probe(spec),
        ProviderId::Codex | ProviderId::Pi | ProviderId::Qwen => ProbeOutcome::Unavailable,
    }
}

fn apply_report_and_emit(
    local_id: LocalSessionId,
    report: QuotaReport,
    usage: &Mutex<UsageSnapshot>,
    event_tx: &Sender<AgentEvent>,
    force: bool,
) {
    let Ok(mut guard) = usage.lock() else {
        return;
    };
    let windows_changed = guard.quota_windows != report.windows;
    if windows_changed {
        guard.quota_windows = report.windows;
    }
    let plan_changed = if let Some(plan) = report.plan_label
        && guard.plan_label.as_deref() != Some(plan.as_str())
    {
        guard.plan_label = Some(plan);
        true
    } else {
        false
    };
    let changed = windows_changed || plan_changed;
    let snapshot = guard.clone();
    drop(guard);

    if let Some(account_label) = report.account_label {
        let _ = event_tx.send_blocking(AgentEvent::AccountUpdated {
            local_id,
            account_label: Some(account_label),
            usage: snapshot,
        });
    } else if changed || force {
        let _ = event_tx.send_blocking(AgentEvent::UsageUpdated {
            local_id,
            usage: snapshot,
        });
    }
}

#[cfg(test)]
mod api_key_tests;
#[cfg(test)]
mod claude_tests;
#[cfg(all(test, unix))]
mod refresh_tests;
#[cfg(test)]
mod tests;
