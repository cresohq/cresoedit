//! Account profiles and agent policy settings.

use std::{collections::BTreeMap, path::PathBuf};

use creso_agents::{
    AccountProfile, AgentProfilesConfig, ApprovalMode, LocalSessionId, PermissionRequest,
    ProviderId, SessionLaunchSpec,
};
use gpui_kit::{BorrowAppContext, Context, Window};
use tracing::info;

use super::events::pick_auto_approve_option;
use crate::agent_registry::AgentRegistry;
use crate::{
    app_state::SharedAgentProfiles, git_panel::AiCommitGenState, workspace::CresoWorkspace,
};

/// Validated inputs for reconnecting an existing chat under a different account profile.
struct SessionAccountSwitchPrep {
    provider: ProviderId,
    profile: AccountProfile,
    binary: PathBuf,
    cwd: PathBuf,
    initial_model: Option<String>,
    initial_config: BTreeMap<String, String>,
    was_connected: bool,
}

impl CresoWorkspace {
    /// Sets the tool approval mode for the active workspace (`Ask`, `Auto`, or `AutoApprove`)
    /// and persists it.
    pub(crate) fn set_agent_approval_mode(
        &mut self,
        mode: ApprovalMode,
        cx: &mut Context<'_, Self>,
    ) {
        let workspace_cwd = self.active_agent_cwd();
        self.update_agent_state(cx, |agents| {
            agents
                .profiles
                .set_approval_mode_for_workspace(&workspace_cwd, mode);
        });
        AgentRegistry::push_approval_mode(&workspace_cwd, mode, cx);
        self.persist_agent_profiles_async(cx);
        self.set_info(format!("Agent approval mode: {}", mode.display_name()));

        // Immediately approve waiting permission requests in this workspace allowed by the policy.
        if matches!(mode, ApprovalMode::Auto | ApprovalMode::AutoApprove) {
            let pending: Vec<(LocalSessionId, PathBuf, PermissionRequest)> =
                self.agent_runtime(cx).map_or_default(|rt| {
                    rt.sessions
                        .iter()
                        .filter_map(|s| {
                            s.pending_permission
                                .clone()
                                .map(|req| (s.local_id, s.cwd.clone(), req))
                        })
                        .collect()
                });
            for (local_id, cwd, req) in pending {
                let allowed = req.can_auto_approve(mode, Some(&cwd));
                if allowed && let Some(opt_id) = pick_auto_approve_option(&req) {
                    self.respond_agent_permission(local_id, req.request_id, opt_id, cx);
                }
            }
        }
        cx.notify();
    }

    /// An approval mode picked in a chat's dropdown; a Claude chat in plan mode also leaves it.
    pub(crate) fn choose_agent_approval_mode(
        &mut self,
        local_id: LocalSessionId,
        mode: ApprovalMode,
        leave_plan: bool,
        cx: &mut Context<'_, Self>,
    ) {
        self.set_agent_approval_mode(mode, cx);
        if leave_plan {
            self.set_claude_plan_mode(local_id, false, cx);
        }
    }

    /// Turns plan mode of the Claude chat `local_id` on or off.
    pub(crate) fn set_claude_plan_mode(
        &mut self,
        local_id: LocalSessionId,
        plan: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        if let Err(err) = AgentRegistry::set_claude_plan_mode(&cwd, local_id, plan, cx) {
            self.report_error(crate::user_error::ErrorDomain::Agent, &err);
        }
        cx.notify();
    }

    /// Enables or disables outbound network for Codex workspace-write sandboxes.
    pub(crate) fn set_codex_network_access(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        self.update_agent_state(cx, |agents| agents.profiles.codex_network_access = enabled);
        AgentRegistry::set_codex_network_access_all(enabled, cx);
        self.persist_agent_profiles_async(cx);
        self.set_info(if enabled {
            String::from("Codex network access enabled")
        } else {
            String::from("Codex network access disabled")
        });
        cx.notify();
    }

    /// Adds a new isolated multi-account profile for a supported provider and saves `agents.json`.
    pub(crate) fn add_agent_profile(
        &mut self,
        provider: ProviderId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let label = self
            .agent_state(cx)
            .new_profile_inputs
            .get(&provider)
            .map_or_default(|input| input.read(cx).value().to_string());
        let root = AgentProfilesConfig::default_profiles_root();
        match self.update_agent_state(cx, |agents| {
            agents
                .profiles
                .add_isolated_profile(provider, &label, &root)
        }) {
            Ok(profile) => {
                if let Some(input) = self
                    .agent_state(cx)
                    .new_profile_inputs
                    .get(&provider)
                    .cloned()
                {
                    input.update(cx, |state, cx| state.set_value("", window, cx));
                }
                self.persist_agent_profiles_async(cx);
                self.set_info(format!(
                    "Created {} profile “{}” — click Sign In to authenticate it.",
                    provider.display_name(),
                    profile.label
                ));
            }
            Err(err) => {
                self.report_error(crate::user_error::ErrorDomain::Agent, &err);
            }
        }
        cx.notify();
    }

    /// Switches the active account profile for `provider`.
    pub(crate) fn select_agent_profile(
        &mut self,
        provider: ProviderId,
        profile_id: &str,
        cx: &mut Context<'_, Self>,
    ) {
        if let Err(err) = self.update_agent_state(cx, |agents| {
            agents.profiles.set_active_profile(provider, profile_id)
        }) {
            self.report_error(crate::user_error::ErrorDomain::Agent, &err);
            cx.notify();
            return;
        }
        self.persist_agent_profiles_async(cx);
        let label = self
            .agent_state(cx)
            .profiles
            .profile_by_id(profile_id)
            .map_or("profile", |p| p.label.as_str())
            .to_owned();
        self.set_info(format!(
            "Active {} account set to “{label}”.",
            provider.display_name()
        ));
        cx.notify();
    }

    /// Switches the account for an existing chat in place — keeps messages and `chat_id`,
    /// reconnects the CLI under the new profile. Remote resume is dropped because session
    /// IDs are account-scoped.
    pub(crate) fn switch_session_account(
        &mut self,
        local_id: LocalSessionId,
        profile_id: &str,
        cx: &mut Context<'_, Self>,
    ) {
        if self
            .agent_session(local_id, cx)
            .is_some_and(|session| session.rewinding)
        {
            return;
        }
        let Some(prep) = self.prepare_session_account_switch(local_id, profile_id, cx) else {
            return;
        };

        let label = prep.profile.label.clone();
        let provider = prep.provider;
        let profile = prep.profile;
        let cwd = self.bound_agent_cwd(cx);
        let approval_mode = self
            .agent_state(cx)
            .profiles
            .approval_mode_for_workspace(&prep.cwd);
        let spec = SessionLaunchSpec {
            provider,
            binary: prep.binary,
            profile: Some(profile.clone()),
            cwd: prep.cwd,
            // Remote IDs belong to the previous account's CLI home — never resume across accounts.
            resume_remote_id: None,
            initial_model: prep.initial_model,
            initial_config: prep.initial_config,
            approval_mode,
            codex_network_access: self.agent_state(cx).profiles.codex_network_access,
            oneshot_text: false,
            access: creso_agents::SessionAccess::Interactive,
            extra_env: Vec::new(),
            restore_cwd: None,
            mcp_servers: Vec::new(),
        };

        match AgentRegistry::switch_session_account(
            &cwd,
            local_id,
            &profile,
            spec,
            prep.was_connected,
            cx,
        ) {
            Ok(live_id) => {
                self.remap_session_id_refs(local_id, live_id);
                self.set_info(format!(
                    "Switched this chat to “{label}” — conversation kept; prior context will be sent with your next message."
                ));
                info!(
                    old_id = local_id,
                    new_id = live_id,
                    provider = %provider,
                    profile = %profile_id,
                    "Switched agent session account in place"
                );
            }
            Err(err) => {
                self.set_error(format!("Failed to switch account: {err}"));
            }
        }
        cx.notify();
    }

    fn prepare_session_account_switch(
        &mut self,
        local_id: LocalSessionId,
        profile_id: &str,
        cx: &mut Context<'_, Self>,
    ) -> Option<SessionAccountSwitchPrep> {
        let (provider, same_profile, cwd, initial_model, initial_config, was_connected) =
            self.agent_session(local_id, cx).map(|session| {
                (
                    session.provider,
                    session.profile_id.as_deref() == Some(profile_id),
                    session.cwd.clone(),
                    session.selected_model.clone(),
                    session.thought_config_overrides(),
                    session.hub_connected,
                )
            })?;
        if !self.agent_state(cx).profiles.has_profile_choice(provider) {
            return None;
        }
        if same_profile {
            self.select_agent_profile(provider, profile_id, cx);
            return None;
        }
        if !self.agent_state(cx).profiles.is_provider_enabled(provider) {
            self.set_error(format!(
                "{} is disabled — enable it in Settings → Providers.",
                provider.display_name()
            ));
            cx.notify();
            return None;
        }

        let profile = self
            .agent_state(cx)
            .profiles
            .profile_by_id(profile_id)
            .cloned();
        let Some(profile) = profile else {
            self.set_error(format!("Account profile “{profile_id}” was not found."));
            cx.notify();
            return None;
        };
        if profile.provider != provider {
            self.set_error(format!(
                "Account “{}” does not belong to {}.",
                profile.label,
                provider.display_name()
            ));
            cx.notify();
            return None;
        }

        let Some(binary) = self.resolve_provider_binary(provider, cx) else {
            self.set_error(format!(
                "{} CLI is not installed yet — install it in Settings → Providers.",
                provider.display_name()
            ));
            cx.notify();
            return None;
        };

        if let Err(err) = self.update_agent_state(cx, |agents| {
            agents.profiles.set_active_profile(provider, profile_id)
        }) {
            self.report_error(crate::user_error::ErrorDomain::Agent, &err);
            cx.notify();
            return None;
        }
        self.persist_agent_profiles_async(cx);

        Some(SessionAccountSwitchPrep {
            provider,
            profile,
            binary,
            cwd,
            initial_model,
            initial_config,
            was_connected,
        })
    }

    pub(super) fn remap_session_id_refs(&mut self, old_id: LocalSessionId, new_id: LocalSessionId) {
        if self.git.ai_commit_gen.session_id() == Some(old_id) {
            self.git.ai_commit_gen = AiCommitGenState::Running(new_id);
        }
    }

    /// Turns the stored API key on or off for an account profile and saves `agents.json`.
    pub(super) fn set_profile_uses_api_key(
        &mut self,
        profile_id: &str,
        enabled: bool,
        cx: &mut Context<'_, Self>,
    ) {
        match self.update_agent_state(cx, |agents| {
            agents
                .profiles
                .set_profile_uses_api_key(profile_id, enabled)
        }) {
            Ok(false) => return,
            Ok(true) => {
                self.persist_agent_profiles_async(cx);
                if let Some(profile) = self.agent_state(cx).profiles.profile_by_id(profile_id) {
                    let profile = profile.clone();
                    AgentRegistry::reset_profile_account(&profile, cx);
                }
                if enabled {
                    self.set_info("New chats on this account use the stored API key.");
                } else {
                    self.refresh_cli_statuses_async(cx);
                    self.set_info("New chats on this account use its own sign-in again.");
                }
            }
            Err(err) => self.report_error(crate::user_error::ErrorDomain::Agent, &err),
        }
        cx.notify();
    }

    /// Runs the chat `local_id` on the stored API key or on its account's sign-in. Picking the
    /// key while it is not known to be stored reads the store off the UI thread first.
    pub(crate) fn choose_chat_api_key(
        &mut self,
        local_id: LocalSessionId,
        use_api_key: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if !use_api_key || super::api_key_choice::StoredApiKeyStatus::get(cx) == Some(true) {
            self.apply_chat_api_key(local_id, use_api_key, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let stored = cx
                .background_executor()
                .spawn(async move {
                    creso_agents::CredentialStore::for_user()
                        .ok_or_else(|| {
                            creso_agents::AgentError::Unsupported(String::from(
                                "no configuration folder",
                            ))
                        })?
                        .is_set(ProviderId::Claude)
                })
                .await;
            let _ = this.update(cx, |ws, cx| match stored {
                Ok(true) => {
                    super::api_key_choice::StoredApiKeyStatus::record(true, cx);
                    ws.apply_chat_api_key(local_id, true, cx);
                }
                Ok(false) => {
                    super::api_key_choice::StoredApiKeyStatus::record(false, cx);
                    ws.set_error("No API key is stored. Set one in Settings → Providers.");
                    cx.notify();
                }
                Err(err) => {
                    tracing::warn!(%err, "could not check the stored Claude Code API key");
                    ws.set_error("The stored API key could not be read.");
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn apply_chat_api_key(
        &mut self,
        local_id: LocalSessionId,
        use_api_key: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        match AgentRegistry::choose_session_api_key(&cwd, local_id, use_api_key, cx) {
            Ok(true) => self.set_info(if use_api_key {
                "This chat now uses the stored API key, starting with your next message."
            } else {
                "This chat now uses the account's sign-in, starting with your next message."
            }),
            Ok(false) => return,
            Err(err) => self.set_error(err),
        }
        cx.notify();
    }

    /// Removes a non-default account profile.
    pub(crate) fn delete_agent_profile(&mut self, profile_id: &str, cx: &mut Context<'_, Self>) {
        match self.update_agent_state(cx, |agents| agents.profiles.remove_profile(profile_id)) {
            Ok(_) => {
                self.persist_agent_profiles_async(cx);
                self.set_info("Removed account profile.");
            }
            Err(err) => self.report_error(crate::user_error::ErrorDomain::Agent, &err),
        }
        cx.notify();
    }

    pub(crate) fn persist_agent_profiles_async(&self, cx: &mut Context<'_, Self>) {
        let config = self.agent_state(cx).profiles.clone();
        cx.update_global::<SharedAgentProfiles, _>(|profiles, _| profiles.persist(config));
    }

    pub(super) fn set_agent_provider_enabled(
        &mut self,
        provider: ProviderId,
        enabled: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if self.update_agent_state(cx, |agents| {
            agents.profiles.set_provider_enabled(provider, enabled)
        }) {
            self.reconcile_agent_visibility(cx);
            self.persist_agent_profiles_async(cx);
            cx.notify();
        }
    }

    /// Wizard: toggles whether `provider` is enabled. The last enabled agent cannot be turned
    /// off, and the default agent moves to an enabled one when it gets disabled.
    pub(crate) fn toggle_onboarding_agent(
        &mut self,
        provider: ProviderId,
        cx: &mut Context<'_, Self>,
    ) {
        let changed = self.update_agent_state(cx, |agents| {
            let profiles = &mut agents.profiles;
            if !profiles.is_provider_enabled(provider) {
                profiles.set_provider_enabled(provider, true);
                return true;
            }
            if profiles.enabled_providers().count() <= 1 {
                return false;
            }
            profiles.set_provider_enabled(provider, false);
            if profiles.default_provider == provider {
                let next = profiles.enabled_providers().next();
                if let Some(next) = next {
                    profiles.default_provider = next;
                }
            }
            true
        });
        if changed {
            self.reconcile_agent_visibility(cx);
            self.persist_agent_profiles_async(cx);
            cx.notify();
        }
    }

    /// Wizard: enables only `provider` and makes it the default agent.
    pub(crate) fn select_only_agent_provider(
        &mut self,
        provider: ProviderId,
        cx: &mut Context<'_, Self>,
    ) {
        let changed = self.update_agent_state(cx, |agents| {
            let profiles = &mut agents.profiles;
            let mut changed = profiles.default_provider != provider;
            profiles.default_provider = provider;
            for other in creso_agents::ALL_PROVIDERS {
                changed |= profiles.set_provider_enabled(other, other == provider);
            }
            changed
        });
        if changed {
            self.reconcile_agent_visibility(cx);
            self.persist_agent_profiles_async(cx);
            cx.notify();
        }
    }

    pub(crate) fn sync_shared_agent_profiles(&mut self, cx: &mut Context<'_, Self>) {
        let profiles = cx.global::<SharedAgentProfiles>().config.clone();
        let visibility_changed = self
            .agent_state(cx)
            .profiles
            .enabled_providers()
            .ne(profiles.enabled_providers());
        self.update_agent_state(cx, |agents| agents.profiles = profiles);
        if visibility_changed {
            self.reconcile_agent_visibility(cx);
        }
        self.status.badge = self.agent_panel.read(cx).status_badge(cx);
        cx.notify();
    }

    fn reconcile_agent_visibility(&mut self, cx: &mut Context<'_, Self>) {
        if self
            .agent_state(cx)
            .archive_filter
            .is_some_and(|provider| !self.agent_state(cx).profiles.is_provider_enabled(provider))
        {
            self.update_agent_state(cx, |agents| agents.archive_filter = None);
        }
        let active_is_hidden =
            self.agent_state(cx)
                .active_chat_id
                .as_deref()
                .is_some_and(|chat_id| {
                    self.agent_runtime(cx)
                        .and_then(|rt| rt.session_by_chat_id(chat_id))
                        .is_some_and(|session| {
                            !self
                                .agent_state(cx)
                                .profiles
                                .is_provider_enabled(session.provider)
                        })
                });
        if active_is_hidden {
            self.modal.agent_option_picker = None;
        }
        if active_is_hidden || self.agent_state(cx).active_chat_id.is_none() {
            let last_visible = self
                .visible_agent_sessions(cx)
                .last()
                .map(|s| s.chat_id.clone());
            self.update_agent_state(cx, |agents| agents.active_chat_id = last_visible);
        }
    }
}
