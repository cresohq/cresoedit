//! What CresoEdit knows about delegation targets between tool calls: the accounts known to be
//! in their usage limit, and the readiness problems the last `list_delegation_targets` found.
//!
//! Filled only from what happens anyway (a turn that hit a usage limit, a listing's probes);
//! nothing polls. A host creates it with the first entry.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jiff::ZonedDateTime;
use jiff::tz::TimeZone;
use tracing::info;

use super::host::{DelegationHost, DelegationSession};
use crate::creso_mcp::delegation::{AccountLimits, LimitAccount, ResolvedTarget};
use crate::{
    AgentProfilesConfig, AgentRunState, ChatProfile, LocalSessionId, ProviderId,
    UsageLimitDecision, UsageLimitTurnInput, decide_usage_limit_continue,
    last_non_empty_assistant_text,
};

/// How long a readiness problem from a listing is trusted for choosing a target.
const PROBE_TRUST: Duration = Duration::from_mins(5);

/// A target's account as probed: provider and profile id.
pub type ProbeKey = (ProviderId, Option<String>);

/// Known usage limits and recent readiness problems.
#[derive(Debug, Default)]
pub struct DelegationKnowledge {
    limits: AccountLimits,
    probes: BTreeMap<ProbeKey, (String, Instant)>,
}

/// The probe key of `target`.
#[must_use]
pub fn probe_key(target: &ResolvedTarget) -> ProbeKey {
    (
        target.provider,
        target.profile.as_ref().map(|profile| profile.id.clone()),
    )
}

/// A snapshot of why targets cannot run now.
#[derive(Debug, Clone)]
pub struct TargetProblems {
    limits: AccountLimits,
    probes: BTreeMap<ProbeKey, String>,
    now: u64,
    tz: TimeZone,
}

impl TargetProblems {
    /// The recent readiness problem, else the usage limit, of `target`.
    #[must_use]
    pub fn of(&self, target: &ResolvedTarget) -> Option<String> {
        self.probes
            .get(&probe_key(target))
            .cloned()
            .or_else(|| self.limit(target))
    }

    /// Only the usage limit of `target` (a fresh probe result covers the rest).
    #[must_use]
    pub fn limit(&self, target: &ResolvedTarget) -> Option<String> {
        self.limits.problem(target, self.now, &self.tz)
    }
}

/// Unix seconds now.
fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The account `session` runs on, or `None` on an API key, an Ollama backend, or a missing
/// profile (no account limit applies).
fn session_account(
    session: &impl DelegationSession,
    profiles: &AgentProfilesConfig,
) -> Option<LimitAccount> {
    match profiles.resolve_chat_profile(session.provider(), session.profile_id()) {
        ChatProfile::Use(Some(profile))
            if profile.is_model_server()
                || profile
                    .with_api_key_choice(session.api_key_choice())
                    .uses_api_key() =>
        {
            None
        }
        ChatProfile::Use(profile) => Some(LimitAccount {
            provider: session.provider(),
            profile_id: profile.map(|profile| profile.id.clone()),
        }),
        ChatProfile::Missing => None,
    }
}

/// A usage limit a turn showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SeenLimit {
    /// The account is free again at this Unix time.
    Until(u64),
    /// The provider named no reset time.
    UnknownReset,
}

impl SeenLimit {
    /// The reset time, when known.
    #[must_use]
    const fn until(self) -> Option<u64> {
        match self {
            Self::Until(until) => Some(until),
            Self::UnknownReset => None,
        }
    }
}

/// The usage limit `session`'s turn just showed, if any. `error` is the turn's error, if any.
#[must_use]
fn session_limit(
    session: &impl DelegationSession,
    error: Option<&str>,
    now: &ZonedDateTime,
) -> Option<SeenLimit> {
    let error = error.or_else(|| {
        (session.run_state() == AgentRunState::Error)
            .then_some(session.last_error())
            .flatten()
    });
    let last = last_non_empty_assistant_text(session.messages());
    let input = match (error, last) {
        (Some(error), last) => UsageLimitTurnInput::Error {
            error,
            last_assistant_text: last,
        },
        (None, Some(last)) => UsageLimitTurnInput::Completed {
            last_assistant_text: last,
        },
        (None, None) => return codex_window_limit(session, now),
    };
    match decide_usage_limit_continue(true, input, session.usage(), now) {
        UsageLimitDecision::Wait(pending) => Some(
            pending
                .send_at_secs()
                .map_or(SeenLimit::UnknownReset, SeenLimit::Until),
        ),
        UsageLimitDecision::GiveUpNoResetTime => Some(SeenLimit::UnknownReset),
        UsageLimitDecision::Ignore => codex_window_limit(session, now),
    }
}

/// A full Codex quota window the session's rate limits report, without any error.
fn codex_window_limit(session: &impl DelegationSession, now: &ZonedDateTime) -> Option<SeenLimit> {
    let now = u64::try_from(now.timestamp().as_second()).unwrap_or_default();
    (session.provider() == ProviderId::Codex)
        .then(|| session.usage().exhausted_until())
        .flatten()
        .filter(|until| *until > now)
        .map(SeenLimit::Until)
}

/// Forgets `provider`'s usage limit on `profile_id` (it was lifted early).
pub fn clear_known_limit<H: DelegationHost>(
    host: &mut H,
    provider: ProviderId,
    profile_id: Option<&str>,
) {
    if host.knowledge().is_some() {
        host.knowledge_mut().limits.clear(provider, profile_id);
    }
}

/// Records the readiness problems a listing found (`None`: ready).
pub fn record_readiness<H: DelegationHost>(host: &mut H, results: Vec<(ProbeKey, Option<String>)>) {
    if results.iter().all(|(_, problem)| problem.is_none()) && host.knowledge().is_none() {
        return;
    }
    let now = host.now();
    let known = host.knowledge_mut();
    for (key, problem) in results {
        match problem {
            Some(problem) => {
                known.probes.insert(key, (problem, now));
            }
            None => {
                known.probes.remove(&key);
            }
        }
    }
}

/// Why targets cannot run at `at`, as far as `known` tells without probing.
#[must_use]
pub fn target_problems(known: Option<&DelegationKnowledge>, at: Instant) -> TargetProblems {
    TargetProblems {
        limits: known.map_or_else(AccountLimits::default, |known| known.limits.clone()),
        probes: known.map_or_else(BTreeMap::new, |known| {
            known
                .probes
                .iter()
                .filter(|(_, (_, seen))| at.saturating_duration_since(*seen) < PROBE_TRUST)
                .map(|(key, (problem, _))| (key.clone(), problem.clone()))
                .collect()
        }),
        now: now_secs(),
        tz: TimeZone::system(),
    }
}

/// Records a usage limit that session `local_id`'s turn just hit.
///
/// The session can be a chat, a Creso Pilot run, or a subagent. Delegation then skips its account
/// until the reset. `error` is the turn's error, if any. Reads memory only.
pub fn note_usage_limit<H: DelegationHost>(
    host: &mut H,
    project: &Path,
    local_id: LocalSessionId,
    error: Option<&str>,
) {
    let Some(session) = host.session(project, local_id) else {
        return;
    };
    let Some(limit) = session_limit(session, error, &ZonedDateTime::now()) else {
        return;
    };
    let Some(account) = host
        .profiles()
        .and_then(|profiles| session_account(session, profiles))
    else {
        return;
    };
    let until = limit.until();
    info!(provider = %account.provider, until, "Account in its usage limit");
    host.knowledge_mut()
        .limits
        .record(account, until, now_secs());
}

#[cfg(test)]
mod tests;
