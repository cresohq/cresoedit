//! Account profiles and agent policy settings.

use creso_ui_agents::editor::{AppChats as _, with_app};
use creso_ui_agents::words::ChatError;
use std::path::PathBuf;

use creso_agents::{
    AgentProfilesConfig, ApprovalMode, LocalSessionId, PermissionRequest, ProviderId,
};
use creso_kit::{BorrowAppContext, Window};

use super::{Chat, ChatContext};
use creso_ui_agents::agent_registry::AgentRegistry;
use creso_ui_agents::agent_registry::account_switch::AccountSwitchOutcome;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

impl Chat {
    /// Sets the tool approval mode for the active workspace (`Ask`, `Auto`, or `AutoApprove`)
    /// and persists it.
    pub(crate) fn set_agent_approval_mode(&mut self, mode: ApprovalMode, cx: &mut ChatContext<'_>) {
        let workspace_cwd = self.active_agent_cwd();
        self.update_agent_state(cx, |agents| {
            agents
                .profiles
                .set_approval_mode_for_workspace(&workspace_cwd, mode);
        });
        AgentRegistry::push_approval_mode(&workspace_cwd, mode, &cx.chats_ref());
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
                if allowed && let Some(opt_id) = req.auto_approve_option() {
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
        cx: &mut ChatContext<'_>,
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
        cx: &mut ChatContext<'_>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        let result = AgentRegistry::set_claude_plan_mode(&cwd, local_id, plan, &mut cx.chats());
        self.finish_agent_request(result, cx);
    }

    /// Enables or disables outbound network for Codex workspace-write sandboxes.
    pub fn set_codex_network_access(&mut self, enabled: bool, cx: &mut ChatContext<'_>) {
        self.update_agent_state(cx, |agents| agents.profiles.codex_network_access = enabled);
        AgentRegistry::set_codex_network_access_all(enabled, &cx.chats_ref());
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
        cx: &mut ChatContext<'_>,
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
                self.report_error(&err);
            }
        }
        cx.notify();
    }

    /// Switches the active account profile for `provider`.
    pub(crate) fn select_agent_profile(
        &mut self,
        provider: ProviderId,
        profile_id: &str,
        cx: &mut ChatContext<'_>,
    ) {
        if let Err(err) = self.update_agent_state(cx, |agents| {
            agents.profiles.set_active_profile(provider, profile_id)
        }) {
            self.report_error(&err);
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
        cx: &mut ChatContext<'_>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        match AgentRegistry::switch_chat_account(&cwd, local_id, profile_id, &mut cx.chats()) {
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
            Err(err) => self.set_error(err.text()),
        }
        cx.notify();
    }

    pub(super) fn remap_session_id_refs(&mut self, old_id: LocalSessionId, new_id: LocalSessionId) {
        self.session_replaced(old_id, new_id);
    }

    /// Turns the stored API key on or off for an account profile and saves `agents.json`.
    pub(super) fn set_profile_uses_api_key(
        &mut self,
        profile_id: &str,
        enabled: bool,
        cx: &mut ChatContext<'_>,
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
                    AgentRegistry::reset_profile_account(&profile, &mut cx.chats());
                }
                if enabled {
                    self.set_info(tr!("agents.profiles.new_chats_on_this_account_use_2"));
                } else {
                    self.refresh_cli_statuses_async(cx);
                    self.set_info(tr!("agents.profiles.new_chats_on_this_account_use"));
                }
            }
            Err(err) => self.report_error(&err),
        }
        cx.notify();
    }

    /// Runs the chat `local_id` on the stored API key or on its account's sign-in. Picking the
    /// key while it is not known to be stored reads the store off the UI thread first.
    pub(crate) fn choose_chat_api_key(
        &mut self,
        local_id: LocalSessionId,
        use_api_key: bool,
        cx: &mut ChatContext<'_>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        if !use_api_key
            || super::api_key_choice::StoredApiKeyStatus::get(&cx.chats_ref()) == Some(true)
        {
            let result =
                AgentRegistry::choose_session_api_key(&cwd, local_id, use_api_key, &mut cx.chats());
            self.report_chat_api_key(use_api_key, result, cx);
            return;
        }
        // The store is read off the UI thread; the answer arrives after this update ended.
        let this = cx.handle();
        AgentRegistry::choose_chat_api_key(
            &cwd,
            local_id,
            use_api_key,
            &mut cx.chats(),
            move |result, cx| {
                with_app(cx, |cx| {
                    let _ =
                        this.update(cx, |ws, cx| ws.report_chat_api_key(use_api_key, result, cx));
                });
            },
        );
    }

    fn report_chat_api_key(
        &mut self,
        use_api_key: bool,
        result: Result<bool, ChatError>,
        cx: &mut ChatContext<'_>,
    ) {
        match result {
            Ok(true) => self.set_info(if use_api_key {
                tr!("agents.profiles.this_chat_now_uses_the_stored")
            } else {
                tr!("agents.profiles.this_chat_now_uses_the_accounts")
            }),
            Ok(false) => return,
            Err(err) => self.set_error(err.text()),
        }
        cx.notify();
    }

    /// Removes a non-default account profile.
    pub(crate) fn delete_agent_profile(&mut self, profile_id: &str, cx: &mut ChatContext<'_>) {
        match self.update_agent_state(cx, |agents| agents.profiles.remove_profile(profile_id)) {
            Ok(_) => {
                self.persist_agent_profiles_async(cx);
                self.set_info(tr!("agents.profiles.removed_account_profile"));
            }
            Err(err) => self.report_error(&err),
        }
        cx.notify();
    }

    pub fn persist_agent_profiles_async(&self, cx: &mut ChatContext<'_>) {
        let config = self.agent_state(cx).profiles.clone();
        cx.update_global::<SharedAgentProfiles, _>(|profiles, _| profiles.persist(config));
    }

    pub(super) fn set_agent_provider_enabled(
        &mut self,
        provider: ProviderId,
        enabled: bool,
        cx: &mut ChatContext<'_>,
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
    pub fn toggle_onboarding_agent(&mut self, provider: ProviderId, cx: &mut ChatContext<'_>) {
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
    pub fn select_only_agent_provider(&mut self, provider: ProviderId, cx: &mut ChatContext<'_>) {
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

    pub fn sync_shared_agent_profiles(&mut self, cx: &mut ChatContext<'_>) {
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
        self.set_status_badge(self.panel().read(cx).status_badge(cx));
        cx.notify();
    }

    fn reconcile_agent_visibility(&mut self, cx: &mut ChatContext<'_>) {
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
            self.chat_window_mut().option_picker = None;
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
