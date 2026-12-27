//! Account profiles and agent policy settings.

use std::path::PathBuf;

use creso_agents::{
    AgentProfilesConfig, ApprovalMode, LocalSessionId, PermissionRequest, ProviderId,
};
use gpui_kit::{BorrowAppContext, Context, Window};

use super::events::pick_auto_approve_option;
use crate::agent_registry::AgentRegistry;
use crate::agent_registry::account_switch::AccountSwitchOutcome;
use crate::{
    app_state::SharedAgentProfiles, git_panel::AiCommitGenState, workspace::CresoWorkspace,
};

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
        self.set_info(tr!(
            "agents.profiles.agent_approval_mode",
            mode = creso_i18n::library_text(mode.display_name())
        ));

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
            String::from(tr!("agents.profiles.codex_network_access_enabled"))
        } else {
            String::from(tr!("agents.profiles.codex_network_access_disabled"))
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
                self.set_info(tr!(
                    "agents.profiles.created_profile_click_sign_in_to",
                    provider = provider.display_name(),
                    profile = profile.label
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
        self.set_info(tr!(
            "agents.profiles.active_account_set_to",
            provider = provider.display_name(),
            label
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
        let cwd = self.bound_agent_cwd(cx);
        match AgentRegistry::switch_chat_account(&cwd, local_id, profile_id, cx) {
            Ok(AccountSwitchOutcome::Switched { live_id, label }) => {
                self.remap_session_id_refs(local_id, live_id);
                self.set_info(tr!(
                    "agents.profiles.switched_this_chat_to_conversation",
                    label
                ));
            }
            Ok(AccountSwitchOutcome::Unchanged { label }) => {
                let provider = self
                    .agent_session(local_id, cx)
                    .map_or("agent", |session| session.provider.display_name());
                self.set_info(tr!(
                    "agents.profiles.active_account_set_to",
                    provider,
                    label
                ));
            }
            Err(err) => self.set_error(err),
        }
        cx.notify();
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
                    self.set_info(tr!("agents.profiles.new_chats_on_this_account_use_2"));
                } else {
                    self.refresh_cli_statuses_async(cx);
                    self.set_info(tr!("agents.profiles.new_chats_on_this_account_use"));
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
        let cwd = self.bound_agent_cwd(cx);
        if !use_api_key || super::api_key_choice::StoredApiKeyStatus::get(cx) == Some(true) {
            let result = AgentRegistry::choose_session_api_key(&cwd, local_id, use_api_key, cx);
            self.report_chat_api_key(use_api_key, result, cx);
            return;
        }
        // The store is read off the UI thread; the answer arrives after this update ended.
        let this = cx.weak_entity();
        AgentRegistry::choose_chat_api_key(&cwd, local_id, use_api_key, cx, move |result, cx| {
            let _ = this.update(cx, |ws, cx| ws.report_chat_api_key(use_api_key, result, cx));
        });
    }

    fn report_chat_api_key(
        &mut self,
        use_api_key: bool,
        result: Result<bool, String>,
        cx: &mut Context<'_, Self>,
    ) {
        match result {
            Ok(true) => self.set_info(if use_api_key {
                tr!("agents.profiles.this_chat_now_uses_the_stored")
            } else {
                tr!("agents.profiles.this_chat_now_uses_the_accounts")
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
                self.set_info(tr!("agents.profiles.removed_account_profile"));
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
