//! Attaching a dormant chat to a new CLI subprocess (see `ensure_session_connected`).

use crate::words::{ChatError, ChatText};
use std::path::Path;

use crate::context::{Cx, ReadCx};
use crate::tools::Tools;
use creso_agents::chat_files::SavedChat;
use creso_agents::{
    AccountProfile, AgentProfilesConfig, AgentRunState, ChatMessageRole, ChatProfile,
    ChatStartOptions, LocalSessionId, ProviderId, SessionLaunchSpec,
};

use super::AgentRegistry;

/// Shown instead of connecting a chat whose account profile no longer exists.
pub(super) fn missing_profile_notice(
    profiles: &AgentProfilesConfig,
    provider: ProviderId,
    profile_id: Option<&str>,
) -> ChatError {
    profiles
        .unsupported_custom_server(provider, profile_id)
        .map_or(ChatError::AccountGone, |server| ChatError::ServerLacksApi {
            server: server.name.clone(),
            provider,
        })
}

/// Moves loaded chats whose Ollama profile is gone (the setting was turned off) to their
/// provider's active profile. Returns the ids of the chats that changed.
pub(super) fn leave_vanished_server_profiles(
    chats: &mut [SavedChat],
    cx: &ReadCx<'_>,
) -> Vec<String> {
    let Some(profiles) = cx.profiles() else {
        return Vec::new();
    };
    chats
        .iter_mut()
        .filter_map(|saved| {
            let moved = profiles.leave_vanished_server_profile(&mut saved.chat);
            moved.then(|| saved.chat.id.clone())
        })
        .collect()
}

/// Sets the model and thinking config `spec` starts with when a chat on `from_profile` switches
/// to `spec.profile` (see [`AgentProfilesConfig::account_switch_start`]).
pub(super) fn fit_account_switch_spec(
    spec: &mut SessionLaunchSpec,
    from_profile: Option<&str>,
    profiles: &AgentProfilesConfig,
) {
    let Some(to) = spec.profile.as_ref() else {
        return;
    };
    let current = ChatStartOptions {
        model: spec.initial_model.take(),
        config: std::mem::take(&mut spec.initial_config),
    };
    let start = profiles.account_switch_start(&spec.cwd, spec.provider, from_profile, to, current);
    spec.initial_model = start.model;
    spec.initial_config = start.config;
}

impl AgentRegistry {
    /// Runs one chat on the stored API key (`use_api_key`) or on its account's sign-in, without
    /// changing the profile default. A connected CLI is closed between turns, so the next message
    /// reconnects in the new mode and resumes the conversation. Returns whether anything changed.
    ///
    /// # Errors
    /// Returns a message when the chat is missing, busy, or its account profile is gone.
    pub fn choose_session_api_key(
        cwd: &Path,
        local_id: LocalSessionId,
        use_api_key: bool,
        cx: &mut Cx<'_>,
    ) -> Result<bool, ChatError> {
        let Some(profiles) = cx.profiles().cloned() else {
            return Err(ChatError::ProfilesUnavailable);
        };
        if !cx.has_global::<Self>() {
            return Err(ChatError::RegistryUnavailable);
        }
        let canonical = super::normalize_workspace_path(cwd);
        let chat_id = cx.update_global::<Self, _>(|reg, cx| {
            let session = reg
                .workspaces
                .get_mut(&canonical)
                .and_then(|rt| rt.session_mut(local_id))
                .ok_or(ChatError::ChatNotOpen)?;
            // The same moments a chat may change provider: between turns, nothing pending.
            if !session.can_switch_provider() {
                return Err(ChatError::TurnRunning);
            }
            let ChatProfile::Use(Some(profile)) =
                profiles.resolve_chat_profile(session.provider, session.profile_id.as_deref())
            else {
                return Err(missing_profile_notice(
                    &profiles,
                    session.provider,
                    session.profile_id.as_deref(),
                ));
            };
            if !session.choose_api_key(profile, use_api_key) {
                return Ok(None);
            }
            if session.has_handoff_history() {
                let notice = if use_api_key {
                    ChatText::RunsOnApiKey
                } else {
                    ChatText::RunsOnSignIn
                };
                session.push_message(ChatMessageRole::System, notice.text(), Vec::new(), false);
            }
            let reconnect = session.hub_connected;
            if reconnect {
                session.mark_parked();
            }
            let chat_id = session.chat_id.clone();
            if reconnect {
                reg.close_hub_session(local_id);
            }
            reg.persist_live_session_inner(&canonical, local_id, cx);
            Ok(Some((chat_id, reconnect)))
        })?;
        let Some((chat_id, reconnected)) = chat_id else {
            return Ok(false);
        };
        if reconnected {
            Tools::revoke_chat(&canonical, &chat_id, cx);
        }
        Ok(true)
    }

    /// Moves a dormant chat whose Ollama profile is gone to its provider's active profile before
    /// it connects, and saves the change.
    pub(super) fn leave_vanished_server_profile(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        profiles: &AgentProfilesConfig,
        cx: &mut Cx<'_>,
    ) {
        cx.update_global::<Self, _>(|reg, cx| {
            let moved = reg
                .workspaces
                .get_mut(canonical_cwd)
                .and_then(|rt| rt.session_mut(local_id))
                .is_some_and(|s| !s.hub_connected && s.leave_vanished_server_profile(profiles));
            if moved {
                reg.persist_live_session_inner(canonical_cwd, local_id, cx);
            }
        });
    }

    pub(super) fn record_connect_error(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        error: ChatError,
        cx: &mut Cx<'_>,
    ) {
        cx.update_global::<Self, _>(|reg, _| {
            if let Some(rt) = reg.workspaces.get_mut(canonical_cwd)
                && let Some(s) = rt.session_mut(local_id)
            {
                s.last_error = Some(error);
                s.run_state = AgentRunState::Error;
            }
        });
    }

    pub(super) fn spawn_reconnected_session(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        provider: ProviderId,
        profile: Option<&AccountProfile>,
        (spec, mcp): (SessionLaunchSpec, creso_chats_client::mcp::SessionMcp),
        cx: &mut Cx<'_>,
    ) -> LocalSessionId {
        let launched_suggestions = spec.prompt_suggestions;
        let new_id = cx.update_global::<Self, _>(|reg, cx| match reg.hub.spawn_session(spec) {
            Ok(live_id) => {
                if let Some(rt) = reg.workspaces.get_mut(canonical_cwd)
                    && let Some(s) = rt.session_mut(local_id)
                {
                    s.local_id = live_id;
                    s.apply_profile(profile);
                    s.set_mcp(mcp);
                    s.prompt_suggestions.launched_enabled = launched_suggestions;
                    s.hub_connected = true;
                    s.run_state = AgentRunState::Connecting;
                    s.turn_started_at = Some(cx.now());
                    s.last_error = None;
                }
                reg.session_index.remove(&local_id);
                reg.session_index
                    .insert(live_id, canonical_cwd.to_path_buf());
                live_id
            }
            Err(err) => {
                let mut failed_chat_id = None;
                if let Some(rt) = reg.workspaces.get_mut(canonical_cwd)
                    && let Some(s) = rt.session_mut(local_id)
                {
                    failed_chat_id = Some(s.chat_id.clone());
                    s.last_error = Some(ChatError::ReconnectFailed {
                        provider,
                        reason: err.to_string(),
                    });
                    s.run_state = AgentRunState::Error;
                }
                if let Some(chat_id) = failed_chat_id {
                    Tools::revoke_chat(canonical_cwd, &chat_id, cx);
                }
                local_id
            }
        });

        Self::ensure_timer_running(cx);
        new_id
    }
}
