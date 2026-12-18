//! Choosing a provider by priority, and usage limits shared by every run of a project.
//!
//! Entries with the same priority share the work: a new run takes the one with the fewest
//! active runs. A higher priority number is only used while every entry with a lower number is
//! limited, unavailable, or already tried in this run. A limit one run hits blocks that account
//! for every other run until it resets ([`SharedLimits`]).

use std::collections::BTreeMap;

use creso_agents::ProviderId;

use crate::fallback::ProviderAvailability;
use crate::settings::PilotProvider;

/// What [`pick_provider`] chooses from. All slices are parallel to `providers`; a missing
/// value counts as available, no active runs, and not tried.
#[derive(Debug, Clone, Copy)]
pub struct ProviderPick<'a> {
    /// The run's provider entries (e.g. [`crate::PilotSettings::providers_for`]).
    pub providers: &'a [PilotProvider],
    /// Availability of each entry for this run.
    pub availability: &'a [ProviderAvailability],
    /// Runs of the project that currently use each entry (across all slots).
    pub active_runs: &'a [usize],
    /// Entries this run already tried (a provider that failed is marked here).
    pub tried: &'a [bool],
    /// Unix seconds now (a limit that has reset counts as available).
    pub now: u64,
}

/// Index of the entry to start: among entries that are available and not tried, the lowest
/// priority group; within it the entry with the fewest active runs; ties go to list order.
///
/// Works for a run's first start (nothing tried) and for falling back after a provider failed
/// (mark the failed entry in `tried`). `None` when no entry can run.
pub fn pick_provider(pick: &ProviderPick<'_>) -> Option<usize> {
    pick.providers
        .iter()
        .enumerate()
        .filter(|(index, _)| {
            !pick.tried.get(*index).copied().unwrap_or(false)
                && pick
                    .availability
                    .get(*index)
                    .is_none_or(|state| is_usable(*state, pick.now))
        })
        .min_by_key(|(index, entry)| {
            (
                entry.priority,
                pick.active_runs.get(*index).copied().unwrap_or(0),
                *index,
            )
        })
        .map(|(index, _)| index)
}

const fn is_usable(state: ProviderAvailability, now: u64) -> bool {
    match state {
        ProviderAvailability::Available => true,
        ProviderAvailability::LimitedUntil(until) => until <= now,
        ProviderAvailability::Unavailable => false,
    }
}

/// The account a usage limit belongs to: the provider and its profile (models of one account
/// share its limit).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LimitKey {
    /// Agent CLI.
    pub provider: ProviderId,
    /// Account profile (`None` = the provider's active profile).
    pub profile_id: Option<String>,
}

impl LimitKey {
    /// The account of a provider entry.
    pub fn of(entry: &PilotProvider) -> Self {
        Self {
            provider: entry.provider,
            profile_id: entry.profile_id.clone(),
        }
    }
}

/// Usage limits seen by any run of a project, so no other slot starts a limited account.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SharedLimits {
    until: BTreeMap<LimitKey, u64>,
}

impl SharedLimits {
    /// Records that `entry`'s account is limited until the Unix time `until` (use now plus the
    /// retry interval when the reset time is unknown). A later known reset wins.
    pub fn mark_limited(&mut self, entry: &PilotProvider, until: u64) {
        let slot = self.until.entry(LimitKey::of(entry)).or_insert(until);
        *slot = (*slot).max(until);
    }

    /// When `entry`'s account is limited at `now`, the Unix time its limit resets.
    pub fn limited_until(&self, entry: &PilotProvider, now: u64) -> Option<u64> {
        self.until
            .get(&LimitKey::of(entry))
            .copied()
            .filter(|until| *until > now)
    }

    /// `true` while `entry`'s account is limited at `now`.
    pub fn is_limited(&self, entry: &PilotProvider, now: u64) -> bool {
        self.limited_until(entry, now).is_some()
    }

    /// Forgets `entry`'s limit (it ran successfully again).
    pub fn clear(&mut self, entry: &PilotProvider) {
        self.until.remove(&LimitKey::of(entry));
    }

    /// Drops limits that have reset by `now`; `true` when one was dropped.
    pub fn clear_expired(&mut self, now: u64) -> bool {
        let before = self.until.len();
        self.until.retain(|_, until| *until > now);
        self.until.len() != before
    }

    /// `true` when no limit is recorded.
    pub fn is_empty(&self) -> bool {
        self.until.is_empty()
    }

    /// Marks the entries whose account is limited as [`ProviderAvailability::LimitedUntil`]
    /// (only entries that are available now; `availability` is parallel to `providers`).
    pub fn apply(
        &self,
        providers: &[PilotProvider],
        availability: &mut [ProviderAvailability],
        now: u64,
    ) {
        for (entry, state) in providers.iter().zip(availability.iter_mut()) {
            if *state == ProviderAvailability::Available
                && let Some(until) = self.limited_until(entry, now)
            {
                *state = ProviderAvailability::LimitedUntil(until);
            }
        }
    }
}

/// How many runs use each of `providers` right now (parallel to `providers`).
///
/// `running` holds the entries the project's other runs currently run with. Entries match by
/// account and model, not by priority ([`PilotProvider::same_entry`]).
pub fn active_runs<'a>(
    providers: &[PilotProvider],
    running: impl IntoIterator<Item = &'a PilotProvider>,
) -> Vec<usize> {
    let mut counts = vec![0; providers.len()];
    for used in running {
        if let Some(index) = providers.iter().position(|entry| entry.same_entry(used))
            && let Some(count) = counts.get_mut(index)
        {
            *count += 1;
        }
    }
    counts
}

#[cfg(test)]
mod tests;
