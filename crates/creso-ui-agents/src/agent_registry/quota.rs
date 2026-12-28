//! Out-of-band account quota refresh, cache seeding, and sibling session synchronization.
//!
//! Live sessions refresh quota over their running protocol loop; parked and restored ACP sessions
//! (including Claude Code, Antigravity, Cursor, GitHub Copilot, Grok, and `OpenCode` Go) probe
//! off-thread through [`AgentHub::probe_quota_async`] without respawning a CLI subprocess.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use creso_agents::{AccountProfile, AgentHub, LocalSessionId, ProviderId, QuotaProbeSpec};
use creso_kit::{App, BorrowAppContext};

use super::AgentRegistry;
use super::cli_cache::SharedCliState;
use super::runtime::WorkspaceAgentRuntime;
use crate::agent_panel::AgentSessionState;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

impl AgentRegistry {
    /// Triggers a usage refresh on live sessions matching `provider` and `profile_id`, or probes
    /// once off-thread when only parked/restored ACP sessions exist for that account.
    pub fn refresh_usage_for_profile(provider: ProviderId, profile_id: &str, cx: &App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let reg = cx.global::<Self>();
        let mut refreshed_live = false;
        let mut parked_candidate: Option<LocalSessionId> = None;

        for rt in reg.workspaces.values() {
            for s in &rt.sessions {
                if s.provider != provider || s.profile_id.as_deref() != Some(profile_id) {
                    continue;
                }
                if s.hub_connected {
                    let _ = reg.hub.refresh_usage(s.local_id);
                    refreshed_live = true;
                } else if parked_candidate.is_none() {
                    parked_candidate = Some(s.local_id);
                }
            }
        }

        if !refreshed_live && let Some(local_id) = parked_candidate {
            Self::refresh_session_quota(local_id, true, cx);
        }
    }

    /// Triggers a forced usage refresh on either a live or parked/restored session.
    pub fn refresh_usage(local_id: LocalSessionId, cx: &App) {
        Self::refresh_session_quota(local_id, true, cx);
    }

    /// Triggers a non-forced quota probe when the user selects a parked/restored ACP session.
    ///
    /// Live sessions already probe on connect and after turns, and the process-wide quota cache
    /// enforces both the 60 s auto-refresh TTL and HTTP 429 `Retry-After` backoff.
    pub fn ensure_usage_probed(local_id: LocalSessionId, cx: &App) {
        Self::refresh_session_quota(local_id, false, cx);
    }

    fn refresh_session_quota(local_id: LocalSessionId, force: bool, cx: &App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let reg = cx.global::<Self>();
        let Some(cwd) = reg.session_index.get(&local_id) else {
            return;
        };
        let Some(session) = reg.workspaces.get(cwd).and_then(|rt| rt.session(local_id)) else {
            return;
        };
        if session.hub_connected {
            if force {
                let _ = reg.hub.refresh_usage(local_id);
            }
            return;
        }
        if !session.provider.supports_quota() || session.provider == ProviderId::Codex {
            return;
        }

        let profiles = cx
            .try_global::<SharedAgentProfiles>()
            .map_or_default(|g| g.config.clone());
        let profile = session
            .profile_id
            .as_deref()
            .and_then(|id| profiles.profile_by_id(id))
            .or_else(|| profiles.active_profile(session.provider))
            .map(|profile| session.chat_profile(profile));
        let binary =
            SharedCliState::resolve_binary(session.provider, &profiles, cx).unwrap_or_default();
        let spec = QuotaProbeSpec {
            provider: session.provider,
            binary,
            profile,
            extra_env: session.run_env.clone(),
        };
        reg.hub
            .probe_quota_async(local_id, spec, session.usage.clone(), force);
    }

    /// Shows `profile`'s account on its chats again and drops the plan and quota windows they
    /// showed, after the profile switched between its own sign-in and the stored API key.
    /// Chats with their own "Use API key" choice keep it, and connected chats keep the mode their
    /// CLI started with as their own choice: the new default applies to new chats.
    pub fn reset_profile_account(profile: &AccountProfile, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|reg, _| {
            let sessions = reg
                .workspaces
                .values_mut()
                .flat_map(|rt| rt.sessions.iter_mut());
            for session in sessions {
                if session.profile_id.as_deref() != Some(profile.id.as_str())
                    || session.api_key_choice.is_some()
                {
                    continue;
                }
                if session.hub_connected {
                    // Its CLI keeps running as it started: pin that, so the chat shows it.
                    session.api_key_choice = Some(!profile.use_api_key);
                } else {
                    session.account_label.clone_from(&profile.account_hint);
                    session.usage.quota_windows.clear();
                    session.usage.plan_label = None;
                }
            }
        });
    }

    /// Populates newly restored sessions from the in-memory quota cache (zero I/O or network).
    pub(super) fn seed_cached_quota_for_sessions(
        canonical_cwd: &Path,
        ids: &[LocalSessionId],
        cx: &mut App,
    ) {
        if ids.is_empty() || !cx.has_global::<Self>() {
            return;
        }
        let profiles = cx
            .try_global::<SharedAgentProfiles>()
            .map_or_default(|g| g.config.clone());
        cx.update_global::<Self, _>(|reg, _| {
            let Some(rt) = reg.workspaces.get_mut(canonical_cwd) else {
                return;
            };
            for &id in ids {
                let Some(session) = rt.session_mut(id) else {
                    continue;
                };
                let profile = session
                    .profile_id
                    .as_deref()
                    .and_then(|pid| profiles.profile_by_id(pid))
                    .or_else(|| profiles.active_profile(session.provider))
                    .map(|profile| session.chat_profile(profile));
                seed_session_quota_from_cache(session, profile.as_ref());
            }
        });
    }
}

/// Seeds `session` from the process-wide in-memory quota cache without performing I/O.
pub(super) fn seed_session_quota_from_cache(
    session: &mut AgentSessionState,
    profile: Option<&AccountProfile>,
) {
    let cached_account =
        AgentHub::apply_cached_quota(session.provider, profile, &mut session.usage);
    if session.account_label.is_none() {
        session.account_label = cached_account;
    }
}

/// Copies updated quota windows and plan metadata from `source_id` onto sibling sessions that
/// share the same `(provider, profile_id)`, returning every workspace path whose UI state changed.
pub(super) fn sync_sibling_quota(
    workspaces: &mut BTreeMap<PathBuf, WorkspaceAgentRuntime>,
    source_cwd: &Path,
    source_id: LocalSessionId,
) -> Vec<PathBuf> {
    let Some((provider, (profile_id, api_key_choice), quota_windows, plan_label, account_label)) =
        workspaces
            .get(source_cwd)
            .and_then(|rt| rt.session(source_id))
            .map(|s| {
                (
                    s.provider,
                    (s.profile_id.clone(), s.api_key_choice),
                    s.usage.quota_windows.clone(),
                    s.usage.plan_label.clone(),
                    s.account_label.clone(),
                )
            })
    else {
        return Vec::new();
    };
    if quota_windows.is_empty() && plan_label.is_none() {
        return Vec::new();
    }

    let mut modified_cwds = Vec::new();
    for (cwd, rt) in workspaces.iter_mut() {
        let mut workspace_changed = false;
        for session in &mut rt.sessions {
            if (cwd == source_cwd && session.local_id == source_id)
                || session.provider != provider
                || session.profile_id != profile_id
                // A chat on its own "Use API key" choice may run on another account.
                || session.api_key_choice != api_key_choice
            {
                continue;
            }
            let windows_changed =
                if !quota_windows.is_empty() && session.usage.quota_windows != quota_windows {
                    session.usage.quota_windows.clone_from(&quota_windows);
                    true
                } else {
                    false
                };
            let plan_changed = if let Some(plan) = &plan_label
                && session.usage.plan_label.as_ref() != Some(plan)
            {
                session.usage.plan_label = Some(plan.clone());
                true
            } else {
                false
            };
            let account_changed = if session.account_label.is_none() && account_label.is_some() {
                session.account_label.clone_from(&account_label);
                true
            } else {
                false
            };
            workspace_changed |= windows_changed || plan_changed || account_changed;
        }
        if workspace_changed {
            modified_cwds.push(cwd.clone());
        }
    }
    modified_cwds
}

#[cfg(test)]
mod tests;
