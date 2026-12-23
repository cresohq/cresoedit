//! Accounts known to be in their usage limit, so delegation skips them until the reset.
//!
//! Filled from what CresoEdit already sees (a chat, Creso Pilot run, or subagent that hit the
//! limit, and Codex quota telemetry); nothing here polls.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::ResolvedTarget;
use crate::ProviderId;

/// How long an account counts as limited when the provider named no reset time.
pub const UNKNOWN_RESET_SECS: u64 = 15 * 60;

/// One account a usage limit applies to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LimitAccount {
    /// Agent CLI.
    pub provider: ProviderId,
    /// Account profile id; `None` is the CLI's own default sign-in.
    pub profile_id: Option<String>,
}

impl LimitAccount {
    /// The account a delegation target signs in with, or `None` when it runs on an API key or a
    /// local Ollama backend (no account limit applies then).
    #[must_use]
    pub fn of_target(target: &ResolvedTarget) -> Option<Self> {
        match &target.profile {
            Some(profile) if profile.is_model_server() || profile.uses_api_key() => None,
            profile => Some(Self {
                provider: target.provider,
                profile_id: profile.as_ref().map(|profile| profile.id.clone()),
            }),
        }
    }
}

/// When a known limit ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitEnd {
    /// Unix time the account is free again.
    pub until: u64,
    /// Whether the provider named that time (otherwise it is a guess).
    pub known: bool,
}

/// The accounts known to be in their usage limit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountLimits {
    until: BTreeMap<LimitAccount, LimitEnd>,
}

impl AccountLimits {
    /// Records at `now` that `account` is limited until `until` (Unix seconds), or for
    /// [`UNKNOWN_RESET_SECS`] when the reset time is unknown. A known reset time replaces a
    /// guess; otherwise the later end wins.
    pub fn record(&mut self, account: LimitAccount, until: Option<u64>, now: u64) {
        let end = until.filter(|until| *until > now).map_or_else(
            || LimitEnd {
                until: now.saturating_add(UNKNOWN_RESET_SECS),
                known: false,
            },
            |until| LimitEnd { until, known: true },
        );
        let entry = self.until.entry(account).or_insert(end);
        if (end.known && !entry.known) || (end.known == entry.known && end.until > entry.until) {
            *entry = end;
        }
    }

    /// Forgets `provider`'s limit on `profile_id` (after an early reset or a redeemed credit).
    /// Returns whether one was known.
    pub fn clear(&mut self, provider: ProviderId, profile_id: Option<&str>) -> bool {
        let before = self.until.len();
        self.until.retain(|account, _| {
            account.provider != provider || account.profile_id.as_deref() != profile_id
        });
        self.until.len() != before
    }

    /// Drops limits that ended by `now`.
    pub fn prune(&mut self, now: u64) {
        self.until.retain(|_, end| end.until > now);
    }

    /// Whether nothing is known.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.until.is_empty()
    }

    /// When `target`'s account is free again, while it is limited at `now`.
    #[must_use]
    pub fn limit_of(&self, target: &ResolvedTarget, now: u64) -> Option<LimitEnd> {
        let account = LimitAccount::of_target(target)?;
        self.until
            .get(&account)
            .copied()
            .filter(|end| end.until > now)
    }

    /// `Usage limit, resets at 14:30` for a limited `target`, in the time zone `tz`.
    #[must_use]
    pub fn problem(&self, target: &ResolvedTarget, now: u64, tz: &TimeZone) -> Option<String> {
        self.limit_of(target, now)
            .map(|end| limit_problem(end, now, tz))
    }
}

/// `Usage limit, resets at 14:30` (or with the date when it is not today).
#[must_use]
pub fn limit_problem(end: LimitEnd, now: u64, tz: &TimeZone) -> String {
    if !end.known {
        return String::from("Usage limit (reset time unknown)");
    }
    format!("Usage limit, resets at {}", reset_time(end.until, now, tz))
}

/// `14:30` today, otherwise `Dec 21 14:30`.
fn reset_time(until: u64, now: u64, tz: &TimeZone) -> String {
    let zoned = |secs: u64| {
        i64::try_from(secs)
            .ok()
            .and_then(|secs| Timestamp::from_second(secs).ok())
            .map(|stamp| stamp.to_zoned_datetime(tz.clone()))
    };
    let (Some(reset), Some(today)) = (zoned(until), zoned(now)) else {
        return String::from("an unknown time");
    };
    if reset.date() == today.date() {
        reset.strftime("%H:%M").to_string()
    } else {
        reset.strftime("%b %-d %H:%M").to_string()
    }
}

#[cfg(test)]
mod tests;
