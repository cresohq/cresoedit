//! Noticing when a Codex account's usage limit is lifted before the reported reset time.
//!
//! While at least one chat or Creso Pilot run waits on a Codex account's limit, the account's
//! rate limits are read again about every [`EARLY_RESET_CHECK_INTERVAL`] (the cheap
//! `account/rateLimits/read` without credit details, off the UI thread). When no quota window is
//! full anymore, [`AgentRegistry::account_limit_reset`] lets everything that waits continue.
//! Without waits there is no timer and no read.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::context::{Cx, ReadCx, Task};
use creso_agents::{AgentProfilesConfig, ProviderId, UsageSnapshot, read_codex_rate_limits};
use creso_pilot::LimitKey;
use tracing::{debug, info};

use super::super::AgentRegistry;
use super::super::cli_cache::SharedCliState;
use super::account_reset::{LimitLift, LimitResetAccount, chat_account};
use crate::agent_panel::AgentSessionState;

/// How often a waited-on Codex account's limits are read again.
pub const EARLY_RESET_CHECK_INTERVAL: Duration = Duration::from_mins(15);

/// The timer and the accounts Creso Pilot runs wait on.
#[derive(Default)]
pub struct EarlyResetWatch {
    /// Accounts each project's Pilot waits on.
    pilot_waits: BTreeMap<PathBuf, BTreeSet<LimitKey>>,
    /// The next check; `None` while nothing waits.
    task: Option<Task<()>>,
}

impl std::fmt::Debug for EarlyResetWatch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EarlyResetWatch")
            .finish_non_exhaustive()
    }
}

impl AgentRegistry {
    /// Sets the accounts `project`'s Creso Pilot runs wait on (shared limits of runs that wait
    /// for a provider). Starts or stops the early reset check as needed.
    pub fn set_pilot_limit_waits(project: &Path, waits: BTreeSet<LimitKey>, cx: &mut Cx<'_>) {
        let current = cx
            .try_global::<EarlyResetWatch>()
            .and_then(|watch| watch.pilot_waits.get(project));
        if current.map_or(waits.is_empty(), |current| *current == waits) {
            return;
        }
        if !cx.has_global::<EarlyResetWatch>() {
            cx.set_global(EarlyResetWatch::default());
        }
        cx.update_global::<EarlyResetWatch, _>(|watch, _| {
            if waits.is_empty() {
                watch.pilot_waits.remove(project);
            } else {
                watch.pilot_waits.insert(project.to_path_buf(), waits);
            }
        });
        Self::rearm_early_reset_watch(cx);
    }

    /// Starts the check when something waits on a Codex limit, and stops it when nothing does.
    pub(super) fn rearm_early_reset_watch(cx: &mut Cx<'_>) {
        let needed = Self::anything_waits_on_codex(cx);
        let running = cx
            .try_global::<EarlyResetWatch>()
            .is_some_and(|watch| watch.task.is_some());
        if needed == running {
            return;
        }
        if !cx.has_global::<EarlyResetWatch>() {
            cx.set_global(EarlyResetWatch::default());
        }
        let task = needed.then(|| Self::spawn_early_reset_check(cx));
        cx.update_global::<EarlyResetWatch, _>(|watch, _| watch.task = task);
    }

    fn spawn_early_reset_check(cx: &ReadCx<'_>) -> Task<()> {
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(EARLY_RESET_CHECK_INTERVAL)
                .await;
            cx.update(Self::check_early_resets);
        })
    }

    fn anything_waits_on_codex(cx: &ReadCx<'_>) -> bool {
        let chats = cx.try_global::<Self>().is_some_and(|reg| {
            reg.workspaces
                .values()
                .flat_map(|rt| rt.sessions.iter())
                .any(waits_early_on_codex)
        });
        chats
            || cx.try_global::<EarlyResetWatch>().is_some_and(|watch| {
                watch
                    .pilot_waits
                    .values()
                    .flatten()
                    .any(|key| key.provider == ProviderId::Codex)
            })
    }

    /// Reads every waited-on account's limits once and arms the next check.
    fn check_early_resets(cx: &mut Cx<'_>) {
        let profiles = cx.profiles().cloned().unwrap_or_default();
        let sessions = cx.try_global::<Self>().map(|reg| {
            reg.workspaces
                .values()
                .flat_map(|rt| rt.sessions.iter())
                .collect::<Vec<_>>()
        });
        let pilot_waits = cx
            .try_global::<EarlyResetWatch>()
            .map(|watch| watch.pilot_waits.values().flatten().collect::<Vec<_>>());
        let accounts = waiting_codex_accounts(
            sessions.into_iter().flatten(),
            pilot_waits.into_iter().flatten(),
            &profiles,
        );
        let binary = SharedCliState::resolve_binary(ProviderId::Codex, &profiles, cx);
        for profile_id in &accounts {
            let (Some(binary), Some(profile)) =
                (binary.clone(), profiles.profile_by_id(profile_id).cloned())
            else {
                continue;
            };
            let account = LimitResetAccount {
                provider: ProviderId::Codex,
                profile_id: profile_id.clone(),
            };
            let read = cx.background_executor().spawn(async move {
                let cwd = std::env::current_dir().unwrap_or_else(|_| std::env::temp_dir());
                read_codex_rate_limits(&binary, &profile, &cwd, true)
            });
            cx.spawn(async move |cx| match read.await {
                Ok(usage) if limit_lifted(&usage) => {
                    info!(profile_id = %account.profile_id, "Codex usage limit lifted early");
                    cx.update(|cx| Self::lift_account_limit(&account, LimitLift::Early, cx));
                }
                Ok(_) => {}
                Err(err) => debug!(%err, "Could not read Codex rate limits for an early reset"),
            })
            .detach();
        }
        let next = (!accounts.is_empty()).then(|| Self::spawn_early_reset_check(cx));
        if cx.has_global::<EarlyResetWatch>() {
            cx.update_global::<EarlyResetWatch, _>(|watch, _| watch.task = next);
        }
    }
}

/// The Codex accounts (resolved profile ids) that waiting chats and Pilot runs wait on.
pub(super) fn waiting_codex_accounts<'a>(
    sessions: impl IntoIterator<Item = &'a AgentSessionState>,
    pilot_waits: impl IntoIterator<Item = &'a LimitKey>,
    profiles: &AgentProfilesConfig,
) -> BTreeSet<String> {
    let chats = sessions
        .into_iter()
        .filter(|s| waits_early_on_codex(s))
        .filter_map(|s| chat_account(s, profiles));
    let runs = pilot_waits
        .into_iter()
        .filter(|key| key.provider == ProviderId::Codex)
        .filter_map(|key| {
            key.profile_id.clone().or_else(|| {
                profiles
                    .active_profile(ProviderId::Codex)
                    .map(|profile| profile.id.clone())
            })
        });
    chats.chain(runs).collect()
}

/// `true` when `session` waits on a Codex limit that an early lift releases.
fn waits_early_on_codex(session: &AgentSessionState) -> bool {
    session.provider == ProviderId::Codex
        && session
            .usage_limit_continue
            .as_ref()
            .is_some_and(|pending| LimitLift::Early.releases(pending.source))
}

/// `true` when a read shows quota windows and none of them is full anymore.
pub(super) fn limit_lifted(usage: &UsageSnapshot) -> bool {
    !usage.quota_windows.is_empty()
        && usage
            .quota_windows
            .iter()
            .all(|window| window.used_percent < 100.0)
}
