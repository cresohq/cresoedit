//! Account-level quota & rate-limit probing for ACP providers.
//!
//! Codex reports its quota windows natively over its app-server RPC protocol. ACP does not carry
//! account rate-limit windows, so this module probes each supported ACP provider out-of-band on a
//! background thread with process-wide caching, concurrent deduplication, and HTTP 429 backoff.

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

use cache::{CacheDecision, CacheKey, ProbeOutcome, QuotaReport, global_cache};

/// Environment variable that suppresses out-of-band quota probing (used by isolated mock tests).
pub(crate) const DISABLE_QUOTA_PROBE_ENV: &str = "CRESO_DISABLE_QUOTA_PROBE";

/// Owned subset of [`SessionLaunchSpec`] required to probe account quota off-thread.
#[derive(Debug, Clone)]
pub(crate) struct QuotaProbeSpec {
    pub(crate) provider: ProviderId,
    pub(crate) binary: PathBuf,
    pub(crate) profile: Option<AccountProfile>,
    pub(crate) extra_env: Vec<(String, String)>,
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

    fn cache_key(&self) -> CacheKey {
        let scope = self
            .profile
            .as_ref()
            .and_then(|profile| profile.config_dir.as_ref())
            .map_or_else(|| String::from("default"), |dir| dir.display().to_string());
        CacheKey {
            provider: self.provider,
            scope,
        }
    }

    fn is_disabled(&self) -> bool {
        http::env_var(&self.extra_env, DISABLE_QUOTA_PROBE_ENV)
            .is_some_and(|val| matches!(val.as_str(), "1" | "true" | "TRUE" | "yes"))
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
            let report = probe_provider_quota(&probe_spec, force);
            if let Some(report) = report {
                apply_report_and_emit(local_id, report, &usage, &event_tx, force);
            } else if force && let Ok(guard) = usage.lock() {
                let _ = event_tx.send_blocking(AgentEvent::UsageUpdated {
                    local_id,
                    usage: guard.clone(),
                });
            }
            thread_in_flight.store(false, Ordering::Release);
        });

        if spawned.is_err() {
            self.in_flight.store(false, Ordering::Release);
        }
    }
}

/// Fetches (or returns cached) account quota for any supported ACP provider.
pub(crate) fn probe_provider_quota(spec: &QuotaProbeSpec, force: bool) -> Option<QuotaReport> {
    if !spec.provider.supports_quota() || spec.is_disabled() {
        return None;
    }
    let key = spec.cache_key();
    let cache = global_cache();
    match cache.begin(&key, force, Instant::now()) {
        CacheDecision::UseCached(cached) => cached,
        CacheDecision::Probe => {
            let outcome = match spec.provider {
                ProviderId::Antigravity => antigravity::probe(spec),
                ProviderId::Claude => claude::probe(spec),
                ProviderId::Cursor => cursor::probe(spec),
                ProviderId::Copilot => copilot::probe(spec),
                ProviderId::Grok => grok::probe(spec),
                ProviderId::OpenCode => opencode::probe(spec),
                ProviderId::Codex | ProviderId::Pi | ProviderId::Qwen => ProbeOutcome::Unavailable,
            };
            debug!(
                provider = spec.provider.as_str(),
                force,
                succeeded = matches!(outcome, ProbeOutcome::Success(_)),
                "Finished ACP quota probe"
            );
            cache.finish(&key, outcome, Instant::now())
        }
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
mod tests;
