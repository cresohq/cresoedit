//! When agent CLIs are probed: lazily on first need, once per process, shared by all callers.
//!
//! App start probes nothing. The first agent feature that needs CLI statuses starts one
//! detection run for the enabled providers; later requests while it runs only queue providers it
//! does not cover. Disabled providers are probed only when asked for explicitly (Settings →
//! Agents). The periodic re-probe is armed by the first run, so a session that never uses agents
//! never wakes up for it.

use std::collections::BTreeSet;

use creso_agents::{ALL_PROVIDERS, AgentProfilesConfig, ProviderId};

/// Providers a detection request covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DetectionScope {
    /// Providers enabled in Settings → Providers (agent panel, chats, Pilot, Remote Companion).
    Enabled,
    /// Every provider, including disabled ones (Settings → Providers shows them all).
    All,
}

/// Providers `scope` asks for under `profiles`.
#[must_use]
pub(super) fn wanted_providers(
    scope: DetectionScope,
    profiles: &AgentProfilesConfig,
) -> BTreeSet<ProviderId> {
    match scope {
        DetectionScope::Enabled => profiles.enabled_providers().collect(),
        DetectionScope::All => ALL_PROVIDERS.into_iter().collect(),
    }
}

/// Scheduling state of CLI detection runs, free of GPUI so it can be unit tested.
#[derive(Debug, Default)]
pub(super) struct CliDetection {
    /// Providers with a status from a finished run.
    probed: BTreeSet<ProviderId>,
    /// Providers of the run in progress.
    running: Option<BTreeSet<ProviderId>>,
    /// Providers requested while a run was in progress; they start when it finishes.
    queued: BTreeSet<ProviderId>,
    /// Whether the periodic re-probe was started.
    refresh_armed: bool,
}

impl CliDetection {
    /// Asks for a known status of every provider in `wanted`.
    ///
    /// Returns the providers to probe now when this starts a run. Providers that are known or
    /// already being probed are skipped, so concurrent requests share one run.
    pub(super) fn ensure(
        &mut self,
        wanted: impl IntoIterator<Item = ProviderId>,
    ) -> Option<BTreeSet<ProviderId>> {
        let missing: BTreeSet<ProviderId> = wanted
            .into_iter()
            .filter(|provider| self.is_missing(*provider))
            .collect();
        self.schedule(missing)
    }

    /// Whether [`Self::ensure`] with `wanted` would start or queue anything.
    #[must_use]
    pub(super) fn needs(&self, wanted: &BTreeSet<ProviderId>) -> bool {
        wanted.iter().any(|provider| self.is_missing(*provider))
    }

    /// Probes `providers` again even when their status is known (re-check, periodic refresh,
    /// after an install). Returns the providers to probe now when this starts a run.
    pub(super) fn refresh(
        &mut self,
        providers: impl IntoIterator<Item = ProviderId>,
    ) -> Option<BTreeSet<ProviderId>> {
        self.schedule(providers.into_iter().collect())
    }

    /// Records that the run in progress finished and returns the next run to start, if any.
    pub(super) fn finish(&mut self) -> Option<BTreeSet<ProviderId>> {
        if let Some(done) = self.running.take() {
            self.probed.extend(done);
        }
        let next = std::mem::take(&mut self.queued);
        self.schedule(next)
    }

    /// Providers a periodic refresh probes again: the known ones still in `wanted`.
    ///
    /// `None` until a run has finished, so the timer has nothing to do in a session without
    /// agent use.
    #[must_use]
    pub(super) fn refresh_targets(
        &self,
        wanted: &BTreeSet<ProviderId>,
    ) -> Option<BTreeSet<ProviderId>> {
        let targets: BTreeSet<ProviderId> = self.probed.intersection(wanted).copied().collect();
        (!targets.is_empty()).then_some(targets)
    }

    /// Returns `true` exactly once, when the first run has started: the caller then starts the
    /// periodic re-probe timer.
    pub(super) fn arm_refresh_timer(&mut self) -> bool {
        if self.refresh_armed || (self.running.is_none() && self.probed.is_empty()) {
            return false;
        }
        self.refresh_armed = true;
        true
    }

    /// Whether a run is in progress.
    #[must_use]
    pub(super) const fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Whether the UI shows the "detecting" state: a run is in progress or none has finished.
    #[must_use]
    pub(super) fn is_detecting(&self) -> bool {
        self.running.is_some() || self.probed.is_empty()
    }

    /// Whether `provider` has no status from a finished run yet.
    #[must_use]
    pub(super) fn is_pending(&self, provider: ProviderId) -> bool {
        !self.probed.contains(&provider)
    }

    /// Neither known nor being probed.
    fn is_missing(&self, provider: ProviderId) -> bool {
        !self.probed.contains(&provider) && !self.is_probing(provider)
    }

    fn is_probing(&self, provider: ProviderId) -> bool {
        self.running
            .as_ref()
            .is_some_and(|running| running.contains(&provider))
            || self.queued.contains(&provider)
    }

    fn schedule(&mut self, providers: BTreeSet<ProviderId>) -> Option<BTreeSet<ProviderId>> {
        if providers.is_empty() {
            return None;
        }
        if self.running.is_some() {
            self.queued.extend(providers);
            return None;
        }
        self.running = Some(providers.clone());
        Some(providers)
    }
}

#[cfg(test)]
mod tests;
