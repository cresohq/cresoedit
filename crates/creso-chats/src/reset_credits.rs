//! Usage-limit reset credits per Codex account (Settings → Providers) and redeeming one.
//!
//! Counts come from the rate limits CresoEdit already reads in live Codex chats
//! ([`ResetCreditStore::record`]). Expanding the Codex card reads each account once more off the
//! UI thread when its data is missing or older than [`CREDITS_CACHE_TTL`]. Redeeming runs
//! `account/rateLimitResetCredit/consume` for that account only; a successful reset lets every
//! chat and Pilot run waiting on the account continue
//! ([`AgentRegistry::account_limit_reset`]).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::context::{Cx, ReadCx};
use creso_agents::{
    AccountProfile, ProviderId, ResetCredits, ResetOutcome, new_idempotency_key,
    read_codex_rate_limits, redeem_codex_reset_credit,
};
use tracing::{debug, info};

use crate::agent_registry::AgentRegistry;
use crate::agent_registry::SharedCliState;
use crate::agent_registry::usage_limit::account_reset::LimitResetAccount;

/// How long a read of an account's credits is reused before the Codex card reads it again.
pub const CREDITS_CACHE_TTL: Duration = Duration::from_mins(10);

/// Reset credits of one account and the state of its redemption.
#[derive(Debug, Clone, Default)]
pub struct AccountCredits {
    /// Latest known credits (`None` = not read yet, or the account reports none).
    pub credits: Option<ResetCredits>,
    /// A redemption runs: the button is disabled.
    pub redeeming: bool,
    /// Result of the last redemption.
    pub result: Option<Result<ResetOutcome, RedeemError>>,
    fetched_at: Option<Instant>,
    loading: bool,
    attempt: Option<RedeemAttempt>,
}

/// Why a redemption got no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedeemError {
    /// The Codex CLI or the account is missing.
    CliMissing,
    /// The account is not signed in with `ChatGPT`.
    SignInNeeded,
    /// Anything else, in the words of Codex or the system.
    Failed(String),
}

impl RedeemError {
    fn from_message(message: String) -> Self {
        let lower = message.to_ascii_lowercase();
        let mentions = |words: &[&str]| words.iter().any(|word| lower.contains(word));
        if mentions(&[
            "authentication required",
            "not signed in",
            "not logged in",
            "requires sign-in",
        ]) {
            Self::SignInNeeded
        } else if mentions(&["not installed"]) {
            Self::CliMissing
        } else {
            Self::Failed(message)
        }
    }
}

/// One redemption attempt: retried with the same idempotency key until it gets an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RedeemAttempt {
    credit_id: Option<String>,
    key: String,
}

impl AccountCredits {
    fn is_fresh(&self, now: Instant) -> bool {
        self.fetched_at
            .is_some_and(|at| now.saturating_duration_since(at) < CREDITS_CACHE_TTL)
    }

    /// The attempt for `credit_id`: the unanswered one when it is for the same credit, a new one
    /// with `new_key` otherwise.
    fn attempt_for(&mut self, credit_id: Option<String>, new_key: String) -> String {
        match &self.attempt {
            Some(attempt) if attempt.credit_id == credit_id => attempt.key.clone(),
            _ => {
                self.attempt = Some(RedeemAttempt {
                    credit_id,
                    key: new_key.clone(),
                });
                new_key
            }
        }
    }
}

/// Reset credits by Codex account profile id.
#[derive(Debug, Default)]
pub struct ResetCreditStore {
    accounts: BTreeMap<String, AccountCredits>,
}

impl ResetCreditStore {
    /// What is known about `profile_id`'s credits.
    #[must_use]
    pub fn account<'a>(profile_id: &str, cx: &'a ReadCx<'_>) -> Option<&'a AccountCredits> {
        cx.try_global::<Self>()?.accounts.get(profile_id)
    }

    /// Stores the credits a live chat of `profile_id` read with its rate limits.
    pub fn record(profile_id: &str, credits: &ResetCredits, cx: &mut Cx<'_>) {
        let now = cx.now();
        let account = Self::account(profile_id, cx);
        let unchanged = account.is_some_and(|account| account.credits.as_ref() == Some(credits));
        if unchanged && account.is_some_and(|account| account.is_fresh(now)) {
            return;
        }
        Self::update(profile_id, cx, |account| {
            account.credits = Some(credits.clone());
            account.fetched_at = Some(now);
        });
        if !unchanged {
            cx.redraw_all();
        }
    }

    /// Reads the credits of every Codex account whose data is missing or stale, off the UI thread
    /// (one read per account at a time).
    pub fn refresh_stale(cx: &mut Cx<'_>) {
        let now = cx.now();
        let stale: Vec<String> = codex_accounts(cx)
            .into_iter()
            .filter(|profile| {
                Self::account(&profile.id, cx)
                    .is_none_or(|account| !account.loading && !account.is_fresh(now))
            })
            .map(|profile| profile.id)
            .collect();
        for profile_id in stale {
            Self::refresh(&profile_id, cx);
        }
    }

    /// Reads `profile_id`'s credits now, off the UI thread, unless a read already runs.
    pub fn refresh(profile_id: &str, cx: &mut Cx<'_>) {
        let Some((binary, profile)) = codex_launch(profile_id, cx) else {
            return;
        };
        if Self::account(profile_id, cx).is_some_and(|account| account.loading) {
            return;
        }
        Self::update(profile_id, cx, |account| account.loading = true);
        let id = profile_id.to_owned();
        let read = cx
            .background_executor()
            .spawn(async move { read_codex_rate_limits(&binary, &profile, &probe_cwd(), false) });
        cx.spawn(async move |cx| {
            let result = read.await;
            cx.update(|cx| {
                if let Err(err) = &result {
                    debug!(%err, profile_id = %id, "Could not read Codex reset credits");
                }
                let now = cx.now();
                Self::update(&id, cx, |account| {
                    account.loading = false;
                    account.fetched_at = Some(now);
                    if let Ok(usage) = result {
                        account.credits = usage.reset_credits;
                    }
                });
                cx.redraw_all();
            });
        })
        .detach();
    }

    /// Redeems one reset credit (`credit_id`, or any when unknown) of `profile_id`'s account.
    /// Ignored while a redemption of that account runs, so a double click redeems once.
    pub fn redeem(profile_id: &str, credit_id: Option<String>, cx: &mut Cx<'_>) {
        if Self::account(profile_id, cx).is_some_and(|account| account.redeeming) {
            return;
        }
        let Some((binary, profile)) = codex_launch(profile_id, cx) else {
            Self::finish(profile_id, &Err(RedeemError::CliMissing), cx);
            return;
        };
        let new_key = match new_idempotency_key() {
            Ok(key) => key,
            Err(err) => {
                Self::finish(
                    profile_id,
                    &Err(RedeemError::from_message(err.to_string())),
                    cx,
                );
                return;
            }
        };
        let mut key = String::new();
        Self::update(profile_id, cx, |account| {
            account.redeeming = true;
            account.result = None;
            key = account.attempt_for(credit_id.clone(), new_key);
        });
        cx.redraw_all();
        info!(%profile_id, "Redeeming a Codex usage-limit reset");
        let id = profile_id.to_owned();
        let redeem = cx.background_executor().spawn(async move {
            redeem_codex_reset_credit(&binary, &profile, &probe_cwd(), credit_id.as_deref(), &key)
                .map_err(|err| RedeemError::from_message(err.to_string()))
        });
        cx.spawn(async move |cx| {
            let result = redeem.await;
            cx.update(|cx| Self::finish(&id, &result, cx));
        })
        .detach();
    }

    fn finish(profile_id: &str, result: &Result<ResetOutcome, RedeemError>, cx: &mut Cx<'_>) {
        info!(%profile_id, ?result, "Codex usage-limit reset finished");
        Self::update(profile_id, cx, |account| {
            account.redeeming = false;
            // Without an answer, a retry of the same credit reuses its idempotency key.
            if result.is_ok() {
                account.attempt = None;
            }
            account.result = Some(result.clone());
        });
        cx.redraw_all();
        if result.is_ok() {
            Self::refresh(profile_id, cx);
        }
        if matches!(result, Ok(ResetOutcome::Reset)) {
            AgentRegistry::refresh_usage_for_profile(ProviderId::Codex, profile_id, cx);
            AgentRegistry::account_limit_reset(
                &LimitResetAccount {
                    provider: ProviderId::Codex,
                    profile_id: profile_id.to_owned(),
                },
                cx,
            );
        }
    }

    fn update(profile_id: &str, cx: &mut Cx<'_>, change: impl FnOnce(&mut AccountCredits)) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
        }
        cx.update_global::<Self, _>(|store, _| {
            change(store.accounts.entry(profile_id.to_owned()).or_default());
        });
    }
}

/// Codex accounts that can have reset credits: signed in with `ChatGPT` (not the API key, not an
/// Ollama backend).
fn codex_accounts(cx: &ReadCx<'_>) -> Vec<AccountProfile> {
    cx.profiles().map_or_default(|shared| {
        shared
            .profiles_for(ProviderId::Codex)
            .into_iter()
            .filter(|profile| !profile.is_model_server() && !profile.uses_api_key())
            .cloned()
            .collect()
    })
}

/// The Codex binary and `profile_id`'s profile, when both exist.
fn codex_launch(profile_id: &str, cx: &ReadCx<'_>) -> Option<(PathBuf, AccountProfile)> {
    let profiles = cx.profiles()?;
    let profile = profiles.profile_by_id(profile_id)?.clone();
    let binary = SharedCliState::resolve_binary(ProviderId::Codex, profiles, cx)?;
    Some((binary, profile))
}

/// Working directory of the one-off app-server (it reads no project files).
fn probe_cwd() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| std::env::temp_dir())
}

#[cfg(test)]
mod tests {
    use super::{AccountCredits, RedeemError};

    #[test]
    fn a_failed_redemption_says_what_is_missing() {
        for (message, error) in [
            (
                "protocol error: chatgpt authentication required for rate limit reset credits",
                RedeemError::SignInNeeded,
            ),
            ("Codex is not installed", RedeemError::CliMissing),
            (
                "timed out waiting for consume",
                RedeemError::Failed(String::from("timed out waiting for consume")),
            ),
        ] {
            assert_eq!(RedeemError::from_message(message.to_owned()), error);
        }
    }

    #[test]
    fn a_retry_of_the_same_credit_reuses_its_idempotency_key() {
        let mut account = AccountCredits::default();
        let first = account.attempt_for(Some(String::from("c1")), String::from("k1"));
        assert_eq!(first, "k1");
        // Retry after an error: same credit, same key.
        let retry = account.attempt_for(Some(String::from("c1")), String::from("k2"));
        assert_eq!(retry, "k1");
        // Another credit is a new attempt.
        let other = account.attempt_for(Some(String::from("c2")), String::from("k3"));
        assert_eq!(other, "k3");
        account.attempt = None;
        assert_eq!(account.attempt_for(None, String::from("k4")), "k4");
    }
}
