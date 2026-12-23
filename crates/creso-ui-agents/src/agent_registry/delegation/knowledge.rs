//! What CresoEdit knows about delegation targets between tool calls: the accounts known to be
//! in their usage limit, and the readiness problems the last `list_delegation_targets` found.
//!
//! Filled only from what happens anyway (a turn that hit a usage limit, a listing's probes);
//! nothing polls. The global exists only after the first entry.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use creso_agents::creso_mcp::delegation::{AccountLimits, LimitAccount, ResolvedTarget};
use creso_agents::{
    AgentProfilesConfig, AgentRunState, ChatProfile, LocalSessionId, ProviderId,
    UsageLimitDecision, UsageLimitTurnInput, decide_usage_limit_continue,
};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use gpui_kit::{App, BorrowAppContext, Global};
use jiff::ZonedDateTime;
use jiff::tz::TimeZone;
use tracing::info;

use super::AgentRegistry;
use crate::agent_panel::AgentSessionState;
use crate::agent_registry::usage_limit::last_non_empty_assistant_text;

/// How long a readiness problem from a listing is trusted for choosing a target.
const PROBE_TRUST: Duration = Duration::from_mins(5);

/// A target's account as probed: provider and profile id.
type ProbeKey = (ProviderId, Option<String>);

/// Known usage limits and recent readiness problems.
#[derive(Debug, Default)]
struct DelegationKnowledge {
    limits: AccountLimits,
    probes: BTreeMap<ProbeKey, (String, Instant)>,
}

impl Global for DelegationKnowledge {}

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
    session: &AgentSessionState,
    profiles: &AgentProfilesConfig,
) -> Option<LimitAccount> {
    match profiles.resolve_chat_profile(session.provider, session.profile_id.as_deref()) {
        ChatProfile::Use(Some(profile))
            if profile.is_model_server() || session.uses_api_key(profile) =>
        {
            None
        }
        ChatProfile::Use(profile) => Some(LimitAccount {
            provider: session.provider,
            profile_id: profile.map(|profile| profile.id.clone()),
        }),
        ChatProfile::Missing => None,
    }
}

/// A usage limit a turn showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeenLimit {
    /// The account is free again at this Unix time.
    Until(u64),
    /// The provider named no reset time.
    UnknownReset,
}

impl SeenLimit {
    /// The reset time, when known.
    #[must_use]
    pub const fn until(self) -> Option<u64> {
        match self {
            Self::Until(until) => Some(until),
            Self::UnknownReset => None,
        }
    }
}

/// The usage limit `session`'s turn just showed, if any. `error` is the turn's error, if any.
#[must_use]
pub fn session_limit(
    session: &AgentSessionState,
    error: Option<&str>,
    now: &ZonedDateTime,
) -> Option<SeenLimit> {
    let error = error.or_else(|| {
        (session.run_state == AgentRunState::Error)
            .then_some(session.last_error.as_deref())
            .flatten()
    });
    let last = last_non_empty_assistant_text(session);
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
    match decide_usage_limit_continue(true, input, &session.usage, now) {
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
fn codex_window_limit(session: &AgentSessionState, now: &ZonedDateTime) -> Option<SeenLimit> {
    let now = u64::try_from(now.timestamp().as_second()).unwrap_or_default();
    (session.provider == ProviderId::Codex)
        .then(|| session.usage.exhausted_until())
        .flatten()
        .filter(|until| *until > now)
        .map(SeenLimit::Until)
}

impl AgentRegistry {
    /// Records that `account` is in its usage limit until `until` (unknown: a short guess).
    pub fn note_account_limit(account: LimitAccount, until: Option<u64>, cx: &mut App) {
        let now = now_secs();
        info!(provider = %account.provider, until, "Account in its usage limit");
        cx.default_global::<DelegationKnowledge>()
            .limits
            .record(account, until, now);
    }

    /// Forgets `provider`'s usage limit on `profile_id` (it was lifted early).
    pub fn clear_account_limit(provider: ProviderId, profile_id: Option<&str>, cx: &mut App) {
        if cx.has_global::<DelegationKnowledge>() {
            cx.update_global::<DelegationKnowledge, _>(|known, _| {
                known.limits.clear(provider, profile_id);
            });
        }
    }

    /// Records the readiness problems a listing found (`None`: ready).
    pub fn record_readiness(results: Vec<(ProbeKey, Option<String>)>, cx: &mut App) {
        if results.iter().all(|(_, problem)| problem.is_none())
            && !cx.has_global::<DelegationKnowledge>()
        {
            return;
        }
        let now = Instant::now();
        let known = cx.default_global::<DelegationKnowledge>();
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

    /// Why targets cannot run now, as far as CresoEdit knows without probing.
    #[must_use]
    pub fn target_problems(cx: &App) -> TargetProblems {
        let now = now_secs();
        let known = cx.try_global::<DelegationKnowledge>();
        TargetProblems {
            limits: known.map_or_else(AccountLimits::default, |known| known.limits.clone()),
            probes: known.map_or_else(BTreeMap::new, |known| {
                known
                    .probes
                    .iter()
                    .filter(|(_, (_, at))| at.elapsed() < PROBE_TRUST)
                    .map(|(key, (problem, _))| (key.clone(), problem.clone()))
                    .collect()
            }),
            now,
            tz: TimeZone::system(),
        }
    }

    /// Records a usage limit that session `local_id`'s turn just hit (a chat, a Creso Pilot
    /// run, or a subagent), so delegation skips its account until the reset. `error` is the
    /// turn's error, if any. Reads memory only.
    pub(in crate::agent_registry) fn note_session_usage_limit(
        canonical: &Path,
        local_id: LocalSessionId,
        error: Option<&str>,
        cx: &mut App,
    ) {
        let Some(session) = cx
            .try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(canonical))
            .and_then(|runtime| runtime.session(local_id))
        else {
            return;
        };
        let now = ZonedDateTime::now();
        let Some(until) = session_limit(session, error, &now) else {
            return;
        };
        let Some(account) = cx
            .try_global::<SharedAgentProfiles>()
            .and_then(|shared| session_account(session, &shared.config))
        else {
            return;
        };
        Self::note_account_limit(account, until.until(), cx);
    }
}

#[cfg(test)]
mod tests;
