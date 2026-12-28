//! Ending usage-limit waits early when one account's limit was lifted: after the user redeemed
//! a reset credit, or when the provider reset the limit before the reported time
//! ([`super::early_reset`]).
//!
//! Every chat on that account that waits sends `continue` right away, and the registered hooks
//! (Creso Pilot) retry their waiting runs.

use std::time::SystemTime;

use creso_agents::delegation::clear_known_limit;
use creso_agents::{AgentProfilesConfig, ChatProfile, ProviderId, ResetTimeSource};
use creso_kit::{App, BorrowAppContext, Global};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use tracing::info;

use super::super::AgentRegistry;
use super::super::delegation::RunHost;
use crate::agent_panel::AgentSessionState;

/// An account whose usage limit was lifted: the provider and the resolved profile id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LimitResetAccount {
    /// Agent CLI.
    pub provider: ProviderId,
    /// Account profile id (never "the active one": resolved before).
    pub profile_id: String,
}

/// Called after an account's usage limit was lifted, with how it was lifted.
pub type LimitResetHook = fn(&LimitResetAccount, LimitLift, &mut App);

/// Hooks told about lifted limits (Creso Pilot registers one).
#[derive(Default)]
struct LimitResetHooks(Vec<LimitResetHook>);

impl Global for LimitResetHooks {}

impl AgentRegistry {
    /// Registers `hook`, called after any account's usage limit was lifted.
    pub fn on_account_limit_reset(hook: LimitResetHook, cx: &mut App) {
        if !cx.has_global::<LimitResetHooks>() {
            cx.set_global(LimitResetHooks::default());
        }
        cx.update_global::<LimitResetHooks, _>(|hooks, _| {
            if !hooks.0.contains(&hook) {
                hooks.0.push(hook);
            }
        });
    }

    /// `account`'s usage limit is free again: every chat on it that waits for the limit sends
    /// `continue` now, and the hooks retry what waits for it.
    pub fn account_limit_reset(account: &LimitResetAccount, cx: &mut App) {
        Self::lift_account_limit(account, LimitLift::Redeemed, cx);
    }

    /// Lets what waits on `account` continue; see [`LimitLift`] for which chats.
    pub(super) fn lift_account_limit(account: &LimitResetAccount, lift: LimitLift, cx: &mut App) {
        clear_known_limit(
            &mut RunHost(cx),
            account.provider,
            Some(&account.profile_id),
        );
        if cx.has_global::<Self>() {
            let profiles = cx
                .try_global::<SharedAgentProfiles>()
                .map_or_default(|shared| shared.config.clone());
            let now = SystemTime::now();
            let released = cx.update_global::<Self, _>(|reg, _| {
                let sessions = reg
                    .workspaces
                    .values_mut()
                    .flat_map(|rt| rt.sessions.iter_mut());
                release_waits_on_account(sessions, account, lift, &profiles, now)
            });
            if released > 0 {
                info!(
                    released,
                    provider = %account.provider,
                    profile_id = %account.profile_id,
                    "Usage limit lifted; waiting chats continue now"
                );
                Self::reschedule_usage_limit_timer(cx);
            }
        }
        let hooks = cx
            .try_global::<LimitResetHooks>()
            .map_or_else(Vec::new, |hooks| hooks.0.clone());
        for hook in hooks {
            hook(account, lift, cx);
        }
    }
}

/// How an account's limit was lifted, which decides the chats that continue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitLift {
    /// A reset credit was redeemed: every chat waiting on the account continues.
    Redeemed,
    /// A read showed no full quota window before the reset time. Only chats whose wait came
    /// from the account's quota windows continue; a limit known only from an error message may
    /// not show in the windows, and continuing would just hit it again.
    Early,
}

impl LimitLift {
    /// `true` when a chat waiting with a reset time from `source` continues.
    #[must_use]
    pub fn releases(self, source: ResetTimeSource) -> bool {
        self == Self::Redeemed || source == ResetTimeSource::UsageSnapshot
    }
}

/// The account profile id a chat runs on, or `None` when it runs on the stored API key, on an
/// Ollama backend, or its profile is gone (no account limit to lift).
pub(crate) fn chat_account(
    session: &AgentSessionState,
    profiles: &AgentProfilesConfig,
) -> Option<String> {
    let ChatProfile::Use(Some(profile)) =
        profiles.resolve_chat_profile(session.provider, session.profile_id.as_deref())
    else {
        return None;
    };
    (!profile.is_model_server() && !session.uses_api_key(profile)).then(|| profile.id.clone())
}

/// Moves the pending `continue` of every chat that waits on `account` to `now`. Returns how many
/// chats were released.
pub(super) fn release_waits_on_account<'a>(
    sessions: impl IntoIterator<Item = &'a mut AgentSessionState>,
    account: &LimitResetAccount,
    lift: LimitLift,
    profiles: &AgentProfilesConfig,
    now: SystemTime,
) -> usize {
    let mut released = 0;
    for session in sessions {
        let waits = session
            .usage_limit_continue
            .as_ref()
            .is_some_and(|pending| lift.releases(pending.source));
        if session.provider != account.provider || !waits {
            continue;
        }
        if chat_account(session, profiles).as_deref() != Some(account.profile_id.as_str()) {
            continue;
        }
        if let Some(pending) = session.usage_limit_continue.as_mut() {
            pending.send_at = pending.send_at.min(now);
            released += 1;
        }
    }
    released
}

#[cfg(test)]
mod tests;
