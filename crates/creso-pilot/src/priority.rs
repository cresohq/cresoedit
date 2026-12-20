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

impl LimitKey {
    /// `true` when this is `provider`'s account `profile_id`. A key without a profile means the
    /// provider's active profile, `active`.
    pub fn is_account(&self, provider: ProviderId, profile_id: &str, active: Option<&str>) -> bool {
        self.provider == provider && self.profile_id.as_deref().or(active) == Some(profile_id)
    }
}

/// Marks entries on `provider`'s account `profile_id` available again after its limit lifted.
///
/// `availability` is parallel to `providers`; `active` as in [`LimitKey::is_account`]. Returns
/// whether any entry is on that account.
pub fn release_account(
    providers: &[PilotProvider],
    availability: &mut [ProviderAvailability],
    provider: ProviderId,
    profile_id: &str,
    active: Option<&str>,
) -> bool {
    let mut on_account = false;
    for (entry, state) in providers.iter().zip(availability.iter_mut()) {
        if !LimitKey::of(entry).is_account(provider, profile_id, active) {
            continue;
        }
        on_account = true;
        if matches!(state, ProviderAvailability::LimitedUntil(_)) {
            *state = ProviderAvailability::Available;
        }
    }
    on_account
}

/// One recorded usage limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Limit {
    /// Unix time the limit resets.
    until: u64,
    /// Unix time the limit was last seen.
    marked_at: u64,
    /// The account's quota windows showed the limit, so a read without a full window means it
    /// was lifted early.
    in_windows: bool,
}

/// Usage limits seen by any run of a project, so no other slot starts a limited account.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SharedLimits {
    until: BTreeMap<LimitKey, Limit>,
}

impl SharedLimits {
    /// Records at `now` that `entry`'s account is limited until the Unix time `until` (use now
    /// plus the retry interval when the reset time is unknown). A later known reset wins.
    pub fn mark_limited(&mut self, entry: &PilotProvider, until: u64, now: u64) {
        self.mark(entry, until, now, false);
    }

    /// Like [`Self::mark_limited`], for a limit the account's quota windows showed (the turn
    /// reported when its full window resets).
    pub fn mark_limited_in_windows(&mut self, entry: &PilotProvider, until: u64, now: u64) {
        self.mark(entry, until, now, true);
    }

    fn mark(&mut self, entry: &PilotProvider, until: u64, now: u64, in_windows: bool) {
        let limit = self.until.entry(LimitKey::of(entry)).or_insert(Limit {
            until,
            marked_at: now,
            in_windows,
        });
        limit.until = limit.until.max(until);
        limit.marked_at = limit.marked_at.max(now);
        limit.in_windows |= in_windows;
    }

    /// `true` while `entry`'s account is limited at `now` by a limit its quota windows showed.
    pub fn is_limited_in_windows(&self, entry: &PilotProvider, now: u64) -> bool {
        self.until
            .get(&LimitKey::of(entry))
            .is_some_and(|limit| limit.in_windows && limit.until > now)
    }

    /// When `entry`'s account is limited at `now`, the Unix time its limit resets.
    pub fn limited_until(&self, entry: &PilotProvider, now: u64) -> Option<u64> {
        self.until
            .get(&LimitKey::of(entry))
            .map(|limit| limit.until)
            .filter(|until| *until > now)
    }

    /// `true` while `entry`'s account is limited at `now`.
    pub fn is_limited(&self, entry: &PilotProvider, now: u64) -> bool {
        self.limited_until(entry, now).is_some()
    }

    /// Forgets `entry`'s limit after a turn that started at `turn_started_at` ran successfully,
    /// but only when that turn started after the limit was seen: a turn that began before
    /// another run hit the limit says nothing about it. `true` when the limit was dropped.
    pub fn clear_after_success(&mut self, entry: &PilotProvider, turn_started_at: u64) -> bool {
        let key = LimitKey::of(entry);
        if self
            .until
            .get(&key)
            .is_some_and(|limit| turn_started_at > limit.marked_at)
        {
            self.until.remove(&key);
            return true;
        }
        false
    }

    /// Forgets the limit of `provider`'s account `profile_id`, lifted before its reset time
    /// (`active` as in [`LimitKey::is_account`]). With `only_in_windows` (a read showed no full
    /// window) only limits the quota windows showed are dropped. `true` when one was dropped.
    pub fn clear_account(
        &mut self,
        provider: ProviderId,
        profile_id: &str,
        active: Option<&str>,
        only_in_windows: bool,
    ) -> bool {
        let before = self.until.len();
        self.until.retain(|key, limit| {
            !key.is_account(provider, profile_id, active) || (only_in_windows && !limit.in_windows)
        });
        self.until.len() != before
    }

    /// Drops limits that have reset by `now`; `true` when one was dropped.
    pub fn clear_expired(&mut self, now: u64) -> bool {
        let before = self.until.len();
        self.until.retain(|_, limit| limit.until > now);
        self.until.len() != before
    }

    /// `true` when no limit is recorded.
    pub fn is_empty(&self) -> bool {
        self.until.is_empty()
    }

    /// Marks the entries whose account is limited as [`ProviderAvailability::LimitedUntil`]
    /// (`availability` is parallel to `providers`). An available entry becomes limited; a run's
    /// own older limit is moved to the later reset another run saw. Unavailable entries stay.
    pub fn apply(
        &self,
        providers: &[PilotProvider],
        availability: &mut [ProviderAvailability],
        now: u64,
    ) {
        for (entry, state) in providers.iter().zip(availability.iter_mut()) {
            let Some(shared) = self.limited_until(entry, now) else {
                continue;
            };
            *state = match *state {
                ProviderAvailability::Available => ProviderAvailability::LimitedUntil(shared),
                ProviderAvailability::LimitedUntil(own) => {
                    ProviderAvailability::LimitedUntil(own.max(shared))
                }
                ProviderAvailability::Unavailable => ProviderAvailability::Unavailable,
            };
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
