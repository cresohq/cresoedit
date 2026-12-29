//! Continuing an existing unattended chat, switching provider, account, model, or start config
//! in place when the picked entry differs from the chat's previous turn.

use std::collections::BTreeMap;
use std::path::Path;

use creso_agents::{AccountProfile, AgentRunState, ProviderId};
use tracing::info;

use super::super::AgentRegistry;
use super::super::cli_cache::SharedCliState;
use super::super::runtime::normalize_workspace_path;
use crate::agent_panel::state::ModelRestart;
use crate::context::{Cx, ReadCx};
use crate::tools::Tools;
use crate::words::ChatError;

/// Target provider, account, model, config, prompt, and environment for continuing an unattended
/// chat ([`AgentRegistry::continue_unattended_chat`]).
pub struct UnattendedContinue<'a> {
    pub project: &'a Path,
    pub chat_id: &'a str,
    pub provider: ProviderId,
    pub profile_id: Option<&'a str>,
    pub model: Option<&'a str>,
    pub initial_config: Option<BTreeMap<String, String>>,
    pub prompt: &'a str,
    pub env: &'a [(String, String)],
}

/// Without the prompt or environment values, which can be long or private.
impl std::fmt::Debug for UnattendedContinue<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UnattendedContinue")
            .field("chat_id", &self.chat_id)
            .field("provider", &self.provider)
            .field("profile_id", &self.profile_id)
            .field("model", &self.model)
            .field("env_len", &self.env.len())
            .finish_non_exhaustive()
    }
}

/// Whether an existing chat can accept an unattended continuation right now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ContinueReadiness {
    Busy,
    Queued,
    Ready,
}

/// Snapshot of a chat before continuing it unattended.
struct ContinueCheck {
    provider: ProviderId,
    profile_id: Option<String>,
    selected_model: Option<String>,
    thought_config: BTreeMap<String, String>,
    readiness: ContinueReadiness,
    hub_connected: bool,
    full_auto: bool,
    run_env_matches: bool,
}

/// Resolved target settings for continuing an unattended chat.
struct ResolvedContinue {
    provider: ProviderId,
    profile: Option<AccountProfile>,
    model: Option<String>,
    config: BTreeMap<String, String>,
    switched: bool,
    needs_restart: bool,
}

impl AgentRegistry {
    /// Reads the current state of `chat_id` in `canonical_cwd` before continuing it.
    fn inspect_unattended_chat(
        canonical_cwd: &Path,
        chat_id: &str,
        env: &[(String, String)],
        cx: &ReadCx<'_>,
    ) -> Option<ContinueCheck> {
        let now = cx.time();
        cx.try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(canonical_cwd))
            .and_then(|rt| rt.session_by_chat_id(chat_id))
            .map(|s| {
                let in_turn = matches!(
                    s.run_state,
                    AgentRunState::Working | AgentRunState::WaitingForApproval
                ) || s.rewinding
                    || s.pending_permission.is_some()
                    || s.pending_plan.is_some()
                    || s.model_restart.holds_queue
                    || s.background.keeps_alive(now)
                    || s.delegation.active > 0
                    || s.delegation.wake.is_some();
                let readiness = if in_turn {
                    ContinueReadiness::Busy
                } else if !s.prompt_queue.is_empty() {
                    ContinueReadiness::Queued
                } else {
                    ContinueReadiness::Ready
                };
                ContinueCheck {
                    provider: s.provider,
                    profile_id: s.profile_id.clone(),
                    selected_model: s.selected_model.clone(),
                    thought_config: s.thought_config_overrides(),
                    readiness,
                    hub_connected: s.hub_connected,
                    full_auto: s.full_auto,
                    run_env_matches: s.run_env == env,
                }
            })
    }

    /// Sends `next.prompt` to an existing chat for an unattended turn.
    ///
    /// When the target provider or account profile differs from the chat's current one, switches
    /// the chat in place (keeping earlier reply authors, recording the switch note, dropping the
    /// old remote session, and enabling history handoff). When only the model, start config, or
    /// environment differs on the same provider and account, keeps the native session and
    /// reconnects with the requested settings.
    ///
    /// # Errors
    /// Returns an error when the chat is inactive, has a turn in progress, or has queued prompts,
    /// or when the target provider is disabled, its CLI is missing, or the prompt is empty or
    /// cannot be sent.
    pub fn continue_unattended_chat(
        next: &UnattendedContinue<'_>,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        let canonical_cwd = normalize_workspace_path(next.project);
        if next.prompt.trim().is_empty() {
            return Err(ChatError::EmptyPrompt);
        }
        let state = Self::inspect_unattended_chat(&canonical_cwd, next.chat_id, next.env, cx)
            .ok_or(ChatError::RunChatInactive)?;
        // First of all: whoever asks must not start a second agent next to this one. Restarting is
        // fine while it only connects; a running turn would be lost.
        match state.readiness {
            ContinueReadiness::Busy => return Err(ChatError::RunChatBusy),
            ContinueReadiness::Queued => return Err(ChatError::RunChatQueue),
            ContinueReadiness::Ready => {}
        }
        let resolved = Self::resolve_unattended_continue(&canonical_cwd, &state, next, cx)?;
        let switched = resolved.switched;
        Self::apply_unattended_continue(&canonical_cwd, next.chat_id, next.env, resolved, cx);
        Self::handle_remote_send_prompt(&canonical_cwd, next.chat_id, next.prompt, cx);
        let outcome = cx
            .try_global::<Self>()
            .and_then(|reg| reg.workspaces.get(&canonical_cwd))
            .and_then(|rt| rt.session_by_chat_id(next.chat_id))
            .map(|s| {
                let active =
                    s.run_state.is_busy() || (!s.prompt_queue.is_empty() && s.last_error.is_none());
                (active, s.last_error.clone())
            });
        match outcome {
            Some((true, _)) => {
                info!(
                    chat_id = %next.chat_id,
                    provider = %next.provider,
                    switched,
                    "Continued unattended agent chat"
                );
                Ok(())
            }
            Some((false, error)) => {
                Self::end_automation(&canonical_cwd, next.chat_id, cx);
                Err(error.unwrap_or(ChatError::PromptNotSent))
            }
            None => Err(ChatError::RunChatInactive),
        }
    }

    /// Validates the target provider and resolves the profile, model, and config to apply.
    fn resolve_unattended_continue(
        canonical_cwd: &Path,
        state: &ContinueCheck,
        next: &UnattendedContinue<'_>,
        cx: &ReadCx<'_>,
    ) -> Result<ResolvedContinue, ChatError> {
        let Some(profiles) = cx.profiles().filter(|_| cx.has_global::<Self>()) else {
            return Err(ChatError::RegistryUnavailable);
        };
        let provider = next.provider;
        if !profiles.is_provider_enabled(provider) {
            return Err(ChatError::AutomationProviderDisabled(provider));
        }
        if SharedCliState::resolve_binary(provider, profiles, cx).is_none() {
            return Err(ChatError::AutomationCliMissing(provider));
        }
        let profile = next
            .profile_id
            .and_then(|id| profiles.profile_by_id(id))
            .filter(|profile| profile.provider == provider)
            .or_else(|| profiles.active_profile(provider))
            .cloned();
        let model = next
            .model
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                profiles
                    .preferred_model_for_workspace(canonical_cwd, provider)
                    .map(ToOwned::to_owned)
            });
        let config = next
            .initial_config
            .clone()
            .unwrap_or_else(|| profiles.preferred_config_for_workspace(canonical_cwd, provider));
        let current_profile_id = state.profile_id.as_deref().or_else(|| {
            profiles
                .active_profile(state.provider)
                .map(|p| p.id.as_str())
        });
        let switched = state.provider != provider
            || current_profile_id != profile.as_ref().map(|p| p.id.as_str());
        let model_changed = state.selected_model != model;
        let config_changed = state.thought_config != config;
        let needs_restart = state.hub_connected
            && (!state.full_auto || model_changed || config_changed || !state.run_env_matches);
        Ok(ResolvedContinue {
            provider,
            profile,
            model,
            config,
            switched,
            needs_restart,
        })
    }

    /// Updates the session in place for `resolved` before the next unattended prompt is sent.
    fn apply_unattended_continue(
        canonical_cwd: &Path,
        chat_id: &str,
        env: &[(String, String)],
        resolved: ResolvedContinue,
        cx: &mut Cx<'_>,
    ) {
        let switched = resolved.switched;
        let mut revoked = false;
        cx.update_global::<Self, _>(|reg, cx| {
            let new_id = if switched || resolved.needs_restart {
                let id = reg.dormant_seq;
                reg.dormant_seq = id.saturating_add(1);
                Some(id)
            } else {
                None
            };
            let old_id = {
                let Some(s) = reg.workspaces.get_mut(canonical_cwd).and_then(|rt| {
                    rt.sessions
                        .iter_mut()
                        .find(|s| !s.ephemeral && s.chat_id == chat_id)
                }) else {
                    return;
                };
                let old_id = s.local_id;
                if let Some(new_id) = new_id.filter(|_| switched) {
                    s.adopt_switched_provider(
                        new_id,
                        resolved.provider,
                        resolved.profile.as_ref(),
                        resolved.model,
                    );
                } else {
                    s.apply_profile(resolved.profile.as_ref());
                    s.selected_model = resolved.model;
                    s.model_restart = ModelRestart::default();
                    s.last_error = None;
                    if let Some(new_id) = new_id {
                        // Its CLI asks for approvals or runs with another model, config, or env:
                        // the next prompt reconnects it in full-auto with the requested settings.
                        s.local_id = new_id;
                        s.mark_parked();
                    }
                }
                s.full_auto = true;
                s.run_env = env.to_vec();
                s.run_config = Some(resolved.config);
                old_id
            };
            if let Some(new_id) = new_id {
                reg.close_hub_session(old_id);
                reg.session_index.remove(&old_id);
                reg.session_index
                    .insert(new_id, canonical_cwd.to_path_buf());
                if switched {
                    reg.persist_live_session_inner(canonical_cwd, new_id, cx);
                }
                revoked = true;
            }
        });
        if revoked {
            Tools::revoke_chat(canonical_cwd, chat_id, cx);
        }
        if switched {
            Self::reschedule_usage_limit_timer(cx);
        }
    }
}
