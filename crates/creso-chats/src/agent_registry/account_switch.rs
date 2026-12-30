//! Moving an existing chat to another account profile, or between the stored API key and the
//! account's sign-in.
//!
//! Shared by the desktop account menu and the Remote Companion, so a switch
//! also works while the chat's project window is closed.

use crate::words::ChatError;
use std::path::Path;

use crate::context::Cx;
use crate::tools::Tools;
use creso_agents::{
    AccountProfile, AgentError, AgentProfilesConfig, ApprovalMode, CredentialStore, LocalSessionId,
    ProviderId, SessionAccess, SessionLaunchSpec,
};
use creso_remote::{AccountSwitch, ChatSwitchReply, RemoteCommand};
use tracing::{info, warn};

use super::runtime::normalize_workspace_path;
use super::{AgentRegistry, SharedCliState};
use crate::agent_panel::account_menu::StoredApiKeyStatus;

/// Result of [`AgentRegistry::switch_chat_account`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountSwitchOutcome {
    /// The chat already ran on the account; it became the provider's active account.
    Unchanged {
        /// Label of the account.
        label: String,
    },
    /// The chat reconnected under the account.
    Switched {
        /// The chat's new session ID.
        live_id: LocalSessionId,
        /// Label of the account.
        label: String,
    },
}

/// The chat facts an account switch starts from.
struct SwitchSource {
    provider: ProviderId,
    profile_id: Option<String>,
    cwd: std::path::PathBuf,
    model: Option<String>,
    config: std::collections::BTreeMap<String, String>,
    connected: bool,
    environment: Vec<(String, String)>,
    approval: ApprovalMode,
    can_switch: bool,
    full_auto: bool,
}

/// Checks that the chat on `provider` may move to `profile_id`, and returns that profile.
fn target_profile(
    profiles: &AgentProfilesConfig,
    provider: ProviderId,
    profile_id: &str,
) -> Result<AccountProfile, ChatError> {
    if !profiles.has_profile_choice(provider) {
        return Err(ChatError::NoAccounts(provider));
    }
    if !profiles.is_provider_enabled(provider) {
        return Err(ChatError::ProviderDisabled(provider));
    }
    let profile = profiles
        .profile_by_id(profile_id)
        .ok_or_else(|| ChatError::AccountNotFound(profile_id.to_owned()))?;
    if profile.provider != provider {
        return Err(ChatError::AccountOfOtherProvider {
            profile: profile.label.clone(),
            provider,
        });
    }
    Ok(profile.clone())
}

impl AgentRegistry {
    /// Switches the account of an existing chat in place: same chat and messages, the CLI
    /// reconnects under the new profile, and the remote resume is dropped because session IDs
    /// belong to one account. The profile also becomes the provider's active account.
    ///
    /// # Errors
    /// Returns why the switch was refused: the chat is busy, gone, or the account or CLI is
    /// unavailable, or the new CLI failed to start.
    pub fn switch_chat_account(
        cwd: &Path,
        local_id: LocalSessionId,
        profile_id: &str,
        cx: &mut Cx<'_>,
    ) -> Result<AccountSwitchOutcome, ChatError> {
        Self::choose_account(cwd, local_id, profile_id, true, cx)
    }

    pub(crate) fn choose_account(
        cwd: &Path,
        local_id: LocalSessionId,
        profile_id: &str,
        make_active: bool,
        cx: &mut Cx<'_>,
    ) -> Result<AccountSwitchOutcome, ChatError> {
        let canonical = normalize_workspace_path(cwd);
        let Some(mut profiles) = cx.profiles().cloned() else {
            return Err(ChatError::ProfilesUnavailable);
        };
        let source = cx
            .try_global::<Self>()
            .and_then(|reg| reg.workspace(&canonical)?.session(local_id))
            .map(|s| SwitchSource {
                provider: s.provider,
                profile_id: s.profile_id.clone(),
                cwd: s.cwd.clone(),
                model: s.selected_model.clone(),
                config: s.thought_config_overrides(),
                connected: s.hub_connected,
                environment: cx.launch_environment(&canonical, &s.run_env),
                approval: s.approval_mode(&canonical, &profiles),
                can_switch: s.can_switch_account(),
                full_auto: s.full_auto,
            })
            .ok_or(ChatError::ChatNotOpen)?;
        let provider = source.provider;
        let profile = target_profile(&profiles, provider, profile_id)?;
        let label = profile.label.clone();
        if source.profile_id.as_deref() == Some(profile_id) {
            if make_active {
                Self::make_active_profile(&mut profiles, provider, profile_id, cx)?;
            }
            return Ok(AccountSwitchOutcome::Unchanged { label });
        }
        if !source.can_switch {
            return Err(ChatError::TurnRunning);
        }
        let binary = SharedCliState::resolve_binary(provider, &profiles, cx)
            .ok_or(ChatError::CliNotFound(provider))?;
        if make_active {
            Self::make_active_profile(&mut profiles, provider, profile_id, cx)?;
        }

        let spec = SessionLaunchSpec {
            provider,
            binary,
            profile: Some(profile.clone()),
            approval_mode: source.approval,
            cwd: source.cwd,
            // Remote IDs belong to the previous account's CLI home — never resume across accounts.
            resume_remote_id: None,
            initial_model: source.model,
            initial_config: source.config,
            codex_network_access: profiles.codex_network_access,
            oneshot_text: false,
            access: SessionAccess::Interactive,
            extra_env: source.environment,
            restore_cwd: None,
            mcp_servers: Vec::new(),
            system_instructions: None,
            prompt_suggestions: !source.full_auto && Self::asks_for_suggestions(provider, cx),
        };
        let live_id = Self::switch_session_account(
            &canonical,
            local_id,
            &profile,
            spec,
            source.connected,
            cx,
        )
        .map_err(|err| ChatError::SwitchFailed(Box::new(err)))?;
        info!(
            old_id = local_id,
            new_id = live_id,
            provider = %provider,
            profile = %profile_id,
            "Switched agent session account in place"
        );
        Ok(AccountSwitchOutcome::Switched { live_id, label })
    }

    /// Switches an existing chat's account profile in place.
    ///
    /// # Errors
    /// Returns an error if the registry or session target is unavailable, or the new CLI fails to start.
    pub fn switch_session_account(
        cwd: &Path,
        local_id: LocalSessionId,
        profile: &creso_agents::AccountProfile,
        mut spec: creso_agents::SessionLaunchSpec,
        was_connected: bool,
        cx: &mut Cx<'_>,
    ) -> Result<LocalSessionId, ChatError> {
        if !cx.has_global::<Self>() {
            return Err(ChatError::RegistryUnavailable);
        }
        let canonical = normalize_workspace_path(cwd);
        let session_meta = cx
            .global::<Self>()
            .workspace(&canonical)
            .and_then(|rt| rt.session(local_id))
            .map(|s| {
                let target_loc = s
                    .target
                    .as_ref()
                    .map(|target| target.location().map(Path::to_path_buf));
                (
                    s.chat_id.clone(),
                    s.cwd.clone(),
                    target_loc,
                    s.profile_id.clone(),
                )
            });
        if let (Some(meta), Some(profiles)) = (&session_meta, cx.profiles()) {
            super::reconnect::fit_account_switch_spec(&mut spec, meta.3.as_deref(), profiles);
        }
        let start_model = spec.initial_model.clone();
        let mcp = match session_meta {
            Some((_, _, Some(location), _)) => {
                spec.cwd = location?;
                spec.restore_cwd = None;
                creso_chats_client::mcp::SessionMcp::default()
            }
            Some((chat_id, run_cwd, None, _)) => {
                crate::editors::attach(&mut spec, &canonical, &run_cwd, &chat_id, cx)
            }
            None => creso_chats_client::mcp::SessionMcp::default(),
        };
        let launched_suggestions = spec.prompt_suggestions;
        let res = cx.update_global::<Self, _>(|reg, cx| {
            if was_connected {
                reg.close_hub_session(local_id);
            }
            match reg.hub.spawn_session(spec) {
                Ok(live_id) => {
                    if let Some(rt) = reg.workspaces.get_mut(&canonical)
                        && let Some(s) = rt.session_mut(local_id)
                    {
                        s.adopt_switched_account(live_id, profile, cx.now());
                        s.selected_model = start_model;
                        s.set_mcp(mcp);
                        s.prompt_suggestions.launched_enabled = launched_suggestions;
                    }
                    reg.session_index.remove(&local_id);
                    reg.session_index.insert(live_id, canonical.clone());
                    reg.persist_live_session_inner(&canonical, live_id, cx);
                    Ok(live_id)
                }
                Err(err) => {
                    let msg = err.to_string();
                    let mut failed_chat_id = None;
                    if let Some(rt) = reg.workspaces.get_mut(&canonical)
                        && let Some(s) = rt.session_mut(local_id)
                    {
                        failed_chat_id = Some(s.chat_id.clone());
                        s.mark_account_switch_failed(profile, &msg);
                        s.selected_model = start_model;
                    }
                    if let Some(chat_id) = failed_chat_id {
                        Tools::revoke_chat(&canonical, &chat_id, cx);
                    }
                    reg.persist_live_session_inner(&canonical, local_id, cx);
                    Err(ChatError::Message(msg))
                }
            }
        });
        Self::reschedule_usage_limit_timer(cx);
        Self::ensure_timer_running(cx);
        res
    }

    /// Makes `profile_id` the active account of `provider` and saves the profiles.
    fn make_active_profile(
        profiles: &mut AgentProfilesConfig,
        provider: ProviderId,
        profile_id: &str,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        profiles
            .set_active_profile(provider, profile_id)
            .map_err(|err| ChatError::Message(err.to_string()))?;
        let config = profiles.clone();
        cx.save_profiles(config);
        Ok(())
    }

    /// Runs one chat on the stored API key (`use_api_key`) or on its account's sign-in (see
    /// [`Self::choose_session_api_key`]). Picking the key while it is not known to be stored
    /// reads the credential store off the UI thread first. `done` gets whether anything changed,
    /// or why the choice was refused.
    pub fn choose_chat_api_key(
        cwd: &Path,
        local_id: LocalSessionId,
        use_api_key: bool,
        cx: &mut Cx<'_>,
        done: impl FnOnce(Result<bool, ChatError>, &mut Cx<'_>) + 'static,
    ) {
        if !use_api_key || StoredApiKeyStatus::get(cx) == Some(true) {
            let result = Self::choose_session_api_key(cwd, local_id, use_api_key, cx);
            done(result, cx);
            return;
        }
        let cwd = cwd.to_path_buf();
        cx.spawn(async move |cx| {
            let stored = cx
                .background_executor()
                .spawn(async move {
                    CredentialStore::for_user()
                        .ok_or_else(|| {
                            AgentError::Unsupported(String::from("no configuration folder"))
                        })?
                        .is_set(ProviderId::Claude)
                })
                .await;
            cx.update(|cx| {
                let result = match stored {
                    Ok(true) => {
                        StoredApiKeyStatus::record(true, cx);
                        Self::choose_session_api_key(&cwd, local_id, true, cx)
                    }
                    Ok(false) => {
                        StoredApiKeyStatus::record(false, cx);
                        Err(ChatError::NoApiKey)
                    }
                    Err(err) => {
                        warn!(%err, "could not check the stored Claude Code API key");
                        Err(ChatError::ApiKeyUnreadable)
                    }
                };
                done(result, cx);
            });
        })
        .detach();
    }

    /// An account, API key, or provider choice from the Remote Companion.
    pub(super) fn dispatch_remote_switch(cwd: &Path, cmd: RemoteCommand, cx: &mut Cx<'_>) {
        match cmd {
            RemoteCommand::SwitchChatAccount {
                chat_id,
                switch,
                reply,
                ..
            } => Self::switch_remote_account(cwd, &chat_id, switch, reply, cx),
            RemoteCommand::SwitchChatProvider {
                chat_id,
                provider,
                reply,
                ..
            } => Self::switch_remote_provider(cwd, &chat_id, provider, reply, cx),
            other => warn!(?other, "Not a chat switch command"),
        }
    }

    /// An account or API key choice from the Remote Companion.
    fn switch_remote_account(
        cwd: &Path,
        chat_id: &str,
        switch: AccountSwitch,
        reply: ChatSwitchReply,
        cx: &mut Cx<'_>,
    ) {
        let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx) else {
            reply.respond(Err(ChatError::ChatNotOpen.text()));
            return;
        };
        match switch {
            AccountSwitch::Profile(profile_id) => {
                let result = Self::switch_chat_account(cwd, local_id, &profile_id, cx);
                if let Err(err) = &result {
                    warn!(%err, chat_id, "Remote account switch refused");
                }
                reply.respond(result.map(|_| ()).map_err(|err| err.text()));
            }
            AccountSwitch::ApiKey(use_api_key) => {
                Self::choose_chat_api_key(cwd, local_id, use_api_key, cx, move |result, _| {
                    reply.respond(result.map(|_| ()).map_err(|err| err.text()));
                });
            }
        }
    }

    /// A provider choice from the Remote Companion.
    fn switch_remote_provider(
        cwd: &Path,
        chat_id: &str,
        provider: ProviderId,
        reply: ChatSwitchReply,
        cx: &mut Cx<'_>,
    ) {
        let result = Self::find_local_id_by_chat_id(cwd, chat_id, cx)
            .ok_or(ChatError::ChatNotOpen)
            .and_then(|local_id| Self::switch_session_provider(cwd, local_id, provider, cx));
        if let Err(err) = &result {
            warn!(%err, chat_id, "Remote provider switch refused");
        }
        reply.respond(result.map_err(|err| err.text()));
    }
}

#[cfg(test)]
mod tests {
    use creso_agents::{AgentProfilesConfig, ProviderId};

    use super::target_profile;
    use crate::words::ChatError;

    #[test]
    fn only_an_enabled_providers_own_accounts_are_targets() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut profiles = AgentProfilesConfig::default();
        let root = tempfile::tempdir()?;
        let work = profiles.add_isolated_profile(ProviderId::Claude, "Work", root.path())?;
        assert_eq!(
            target_profile(&profiles, ProviderId::Claude, &work.id)?.label,
            "Work"
        );
        assert!(target_profile(&profiles, ProviderId::Claude, "missing").is_err());
        let codex = target_profile(&profiles, ProviderId::Codex, &work.id);
        assert!(codex.is_err_and(|err| matches!(err, ChatError::AccountOfOtherProvider { .. })));
        profiles.set_provider_enabled(ProviderId::Claude, false);
        let disabled = target_profile(&profiles, ProviderId::Claude, &work.id);
        assert!(disabled.is_err_and(|err| err == ChatError::ProviderDisabled(ProviderId::Claude)));
        Ok(())
    }
}
