//! Usage limits of every agent account for the Remote Companion's Usage view.
//!
//! Nothing runs until a phone opens the view: [`AccountUsageStore::answer`] answers at once with
//! the known values and reads stale accounts off the UI thread, a few at a time. ACP providers
//! share the process-wide quota cache with the chats; Codex values are kept here, because its
//! limits come from a short-lived app server per account or from a live chat.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use creso_agents::{
    ALL_PROVIDERS, AccountProfile, AccountQuota, AgentProfilesConfig, ProviderId, QuotaProbeSpec,
    UsageSnapshot, cached_account_quota, read_account_quota, read_codex_rate_limits,
};
use creso_remote::{
    AccountUsageDto, AccountUsageReply, AccountUsageResponse, UsageLimitDto, UsageProblem,
};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use gpui_kit::{App, BorrowAppContext, Global};
use tracing::debug;

use crate::agent_registry::SharedCliState;
use crate::reset_credits::ResetCreditStore;

/// Accounts read at the same time (each Codex read starts an app server).
const MAX_PARALLEL_READS: usize = 4;
/// How long an attempt counts as recent when the view opens.
const REUSE: Duration = Duration::from_secs(60);
/// Shortest time between two reads of an account asked for with **Refresh**.
const MIN_INTERVAL: Duration = Duration::from_secs(3);

/// Read state of one account.
#[derive(Debug, Default)]
struct AccountReads {
    /// A read waits or runs.
    loading: bool,
    /// End of the last read, successful or not.
    attempted_at: Option<Instant>,
    /// Codex only: last known values and when they were read.
    codex: Option<(UsageSnapshot, Instant)>,
    /// The last read failed because the account is not signed in.
    signed_out: bool,
}

impl AccountReads {
    fn is_due(&self, force: bool, now: Instant) -> bool {
        let reuse = if force { MIN_INTERVAL } else { REUSE };
        !self.loading
            && self
                .attempted_at
                .is_none_or(|at| now.saturating_duration_since(at) >= reuse)
    }

    fn finish(&mut self, result: ReadResult, now: Instant) {
        self.loading = false;
        self.attempted_at = Some(now);
        self.signed_out = matches!(result, ReadResult::SignedOut);
        if self.signed_out {
            self.codex = None;
        }
        if let ReadResult::Codex(mut usage) = result {
            // Only live chats report the plan; keep it.
            if usage.plan_label.is_none() {
                usage.plan_label = self.codex.take().and_then(|(old, _)| old.plan_label);
            }
            self.codex = Some((usage, now));
        }
    }

    fn codex_quota(&self, now: Instant) -> Option<AccountQuota> {
        let (usage, at) = self.codex.as_ref()?;
        Some(AccountQuota {
            windows: usage.quota_windows.clone(),
            plan_label: usage.plan_label.clone(),
            age: now.saturating_duration_since(*at),
        })
    }
}

/// Outcome of one account read.
#[derive(Debug)]
enum ReadResult {
    /// The quota cache holds the outcome.
    Cached,
    Codex(UsageSnapshot),
    SignedOut,
    Failed,
}

#[derive(Debug)]
struct ReadJob {
    profile: AccountProfile,
    binary: Option<PathBuf>,
    force: bool,
}

impl ReadJob {
    /// Reads the account. Blocks on the provider's CLI or API.
    fn run(self) -> ReadResult {
        if self.profile.provider != ProviderId::Codex {
            let spec = QuotaProbeSpec {
                provider: self.profile.provider,
                binary: self.binary.unwrap_or_default(),
                profile: Some(self.profile),
                extra_env: Vec::new(),
            };
            read_account_quota(&spec, self.force);
            return ReadResult::Cached;
        }
        let Some(binary) = self.binary else {
            return ReadResult::Failed;
        };
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::env::temp_dir());
        match read_codex_rate_limits(&binary, &self.profile, &cwd, true) {
            Ok(usage) => ReadResult::Codex(usage),
            Err(err) => {
                debug!(%err, profile_id = %self.profile.id, "Could not read Codex usage limits");
                if is_signed_out(&err.to_string()) {
                    ReadResult::SignedOut
                } else {
                    ReadResult::Failed
                }
            }
        }
    }
}

/// Reads of the accounts by profile id. Set only once a phone opened the Usage view.
#[derive(Debug, Default)]
pub struct AccountUsageStore {
    accounts: BTreeMap<String, AccountReads>,
    queue: VecDeque<ReadJob>,
    running: usize,
}

impl Global for AccountUsageStore {}

impl AccountUsageStore {
    /// Answers `reply` with [`Self::overview`], once it is known which CLIs are installed.
    pub fn answer(force: bool, reply: AccountUsageReply, cx: &mut App) {
        let Some(detected) = SharedCliState::wait_for_detection(cx) else {
            reply.respond(Self::overview(force, cx));
            return;
        };
        cx.spawn(async move |cx| {
            // Closed when the detection ends.
            let _ = detected.recv().await;
            cx.update(|cx| reply.respond(Self::overview(force, cx)));
        })
        .detach();
    }

    /// The accounts with their last known limits. Starts reading those whose values are missing
    /// or old (`force`: all but the ones read a moment ago) and marks them as refreshing.
    fn overview(force: bool, cx: &mut App) -> AccountUsageResponse {
        let profiles = cx
            .try_global::<SharedAgentProfiles>()
            .map_or_default(|shared| shared.config.clone());
        let accounts: Vec<AccountProfile> = cx
            .try_global::<SharedCliState>()
            .map_or_default(|cli| usage_accounts(&profiles, |provider| cli.is_installed(provider)))
            .into_iter()
            .cloned()
            .collect();
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
        }
        let now = Instant::now();
        let due: Vec<&AccountProfile> = accounts
            .iter()
            .filter(|profile| {
                cx.global::<Self>()
                    .accounts
                    .get(&profile.id)
                    .is_none_or(|reads| reads.is_due(force, now))
            })
            .collect();
        let jobs: Vec<ReadJob> = due
            .into_iter()
            .map(|profile| ReadJob {
                binary: SharedCliState::resolve_binary(profile.provider, &profiles, cx),
                profile: profile.clone(),
                force,
            })
            .collect();
        if !jobs.is_empty() {
            cx.update_global::<Self, _>(|store, _| {
                for job in jobs {
                    let reads = store.accounts.entry(job.profile.id.clone()).or_default();
                    reads.loading = true;
                    store.queue.push_back(job);
                }
            });
            Self::start_reads(cx);
        }

        let now_secs = unix_now_secs();
        let store = cx.global::<Self>();
        AccountUsageResponse {
            accounts: accounts
                .iter()
                .map(|profile| {
                    let reads = store.accounts.get(&profile.id);
                    let quota = if profile.provider == ProviderId::Codex {
                        reads.and_then(|reads| reads.codex_quota(now))
                    } else {
                        cached_account_quota(profile.provider, Some(profile))
                    };
                    account_dto(profile, reads, quota, now_secs)
                })
                .collect(),
        }
    }

    /// Takes over what a live Codex chat of `profile_id` just read: its reset credits for
    /// Settings, and its limits, so the Usage view does not start an app server for them (only
    /// once a phone has opened the view).
    pub fn record_codex(profile_id: &str, usage: UsageSnapshot, cx: &mut App) {
        // Only a full read of the limits carries credits; other account updates repeat windows
        // of unknown age.
        let Some(credits) = &usage.reset_credits else {
            return;
        };
        ResetCreditStore::record(profile_id, credits, cx);
        if usage.quota_windows.is_empty() || !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|store, _| {
            let reads = store.accounts.entry(profile_id.to_owned()).or_default();
            let now = Instant::now();
            reads.codex = Some((usage, now));
            reads.attempted_at = Some(now);
            reads.signed_out = false;
        });
    }

    /// Starts waiting reads up to [`MAX_PARALLEL_READS`].
    fn start_reads(cx: &mut App) {
        let jobs: Vec<ReadJob> = cx.update_global::<Self, _>(|store, _| {
            let free = MAX_PARALLEL_READS.saturating_sub(store.running);
            let count = free.min(store.queue.len());
            store.running += count;
            store.queue.drain(..count).collect()
        });
        for job in jobs {
            let id = job.profile.id.clone();
            let read = cx.background_executor().spawn(async move { job.run() });
            cx.spawn(async move |cx| {
                let result = read.await;
                cx.update(|cx| {
                    cx.update_global::<Self, _>(|store, _| {
                        store.running = store.running.saturating_sub(1);
                        let reads = store.accounts.entry(id).or_default();
                        reads.finish(result, Instant::now());
                    });
                    Self::start_reads(cx);
                });
            })
            .detach();
        }
    }
}

/// Current time as Unix seconds.
pub(crate) fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Accounts of the enabled, installed providers that report limits, in provider order. Accounts
/// on an API key or on Ollama have none.
fn usage_accounts(
    profiles: &AgentProfilesConfig,
    installed: impl Fn(ProviderId) -> bool,
) -> Vec<&AccountProfile> {
    ALL_PROVIDERS
        .iter()
        .copied()
        .filter(|&provider| {
            provider.supports_quota()
                && profiles.is_provider_enabled(provider)
                && installed(provider)
        })
        .flat_map(|provider| profiles.profiles_for(provider))
        .filter(|profile| !profile.skips_account_usage())
        .collect()
}

fn account_dto(
    profile: &AccountProfile,
    reads: Option<&AccountReads>,
    quota: Option<AccountQuota>,
    now_secs: u64,
) -> AccountUsageDto {
    let refreshing = reads.is_some_and(|reads| reads.loading);
    let signed_out = reads.is_some_and(|reads| reads.signed_out);
    let has_limits = quota.as_ref().is_some_and(|q| !q.windows.is_empty());
    let problem = if has_limits || refreshing {
        None
    } else if signed_out {
        Some(UsageProblem::NotSignedIn)
    } else {
        Some(UsageProblem::NoData)
    };
    let (limits, plan_label, age_secs) = quota.map_or_default(|quota| {
        (
            UsageLimitDto::from_windows(&quota.windows, now_secs),
            quota.plan_label,
            Some(quota.age.as_secs()),
        )
    });
    AccountUsageDto {
        provider: profile.provider,
        provider_label: profile.provider.display_name().to_owned(),
        account_label: profile.label.clone(),
        plan_label,
        limits,
        age_secs,
        refreshing,
        problem,
    }
}

/// Whether a Codex app server error says that the account has no sign-in.
fn is_signed_out(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    ["authentication required", "not logged in", "not signed in"]
        .iter()
        .any(|hint| message.contains(hint))
}

#[cfg(test)]
mod tests;
