//! Account profiles and agent policy settings.

use std::path::PathBuf;

use creso_agents::{
    AgentProfilesConfig, ApprovalMode, LocalSessionId, PermissionRequest, ProviderId,
    SessionLaunchSpec,
};
use gpui_kit::{BorrowAppContext, Context, Window};
use tracing::info;

use super::events::pick_auto_approve_option;
use super::state::SessionAccountSwitchPrep;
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
        self.agents
            .profiles
            .set_approval_mode_for_workspace(&workspace_cwd, mode);
        self.persist_agent_profiles_async(cx);
        self.set_info(format!("Agent approval mode: {}", mode.display_name()));

        // Immediately approve waiting permission requests in this workspace allowed by the policy.
        if matches!(mode, ApprovalMode::Auto | ApprovalMode::AutoApprove) {
            let pending: Vec<(LocalSessionId, PathBuf, PermissionRequest)> = self
                .agents
                .sessions
                .iter()
                .filter(|s| s.state.cwd.as_path() == workspace_cwd.as_path())
                .filter_map(|s| {
                    s.state
                        .pending_permission
                        .clone()
                        .map(|req| (s.state.local_id, s.state.cwd.clone(), req))
                })
                .collect();
            for (local_id, cwd, req) in pending {
                let allowed = req.can_auto_approve(mode, Some(&cwd));
                if allowed && let Some(opt_id) = pick_auto_approve_option(&req) {
                    self.respond_agent_permission(local_id, req.request_id, opt_id, cx);
                }
            }
        }
        cx.notify();
    }

    /// Enables or disables outbound network for Codex workspace-write sandboxes.
    pub(crate) fn set_codex_network_access(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        self.agents.profiles.codex_network_access = enabled;
        self.agents.hub.set_codex_network_access_all(enabled);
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
            .agents
            .new_profile_inputs
            .get(&provider)
            .map_or_default(|input| input.read(cx).value().to_string());
        let root = AgentProfilesConfig::default_profiles_root();
        match self
            .agents
            .profiles
            .add_isolated_profile(provider, &label, &root)
        {
            Ok(profile) => {
                if let Some(input) = self.agents.new_profile_inputs.get(&provider) {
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
        if let Err(err) = self
            .agents
            .profiles
            .set_active_profile(provider, profile_id)
        {
            self.report_error(crate::user_error::ErrorDomain::Agent, &err);
            cx.notify();
            return;
        }
        self.persist_agent_profiles_async(cx);
        let label = self
            .agents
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
            .agents
            .session(local_id)
            .is_some_and(|session| session.rewinding)
        {
            return;
        }
        let Some(prep) = self.prepare_session_account_switch(local_id, profile_id, cx) else {
            return;
        };
        if prep.was_connected {
            self.agents.hub.close_session(local_id);
        }

        let label = prep.profile.label.clone();
        let provider = prep.provider;
        let profile = prep.profile;
        let approval_mode = self.agents.profiles.approval_mode_for_workspace(&prep.cwd);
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
            codex_network_access: self.agents.profiles.codex_network_access,
            oneshot_text: false,
        };

        match self.agents.hub.spawn_session(spec) {
            Ok(live_id) => {
                if let Some(s) = self.agents.session_mut(local_id) {
                    s.state.adopt_switched_account(live_id, &profile);
                }
                self.remap_session_id_refs(local_id, live_id);
                self.persist_live_session(live_id, cx);
                self.ensure_working_timer_running(cx);
                self.set_info(format!(
                    "Switched this chat to “{label}” — conversation kept, new CLI session."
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
                if let Some(s) = self.agents.session_mut(local_id) {
                    s.state
                        .mark_account_switch_failed(&profile, &err.to_string());
                }
                self.persist_live_session(local_id, cx);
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
            self.agents.session(local_id).map(|session| {
                (
                    session.state.provider,
                    session.state.profile_id.as_deref() == Some(profile_id),
                    session.state.cwd.clone(),
                    session.state.selected_model.clone(),
                    session.state.thought_config_overrides(),
                    session.state.hub_connected,
                )
            })?;
        if !provider.supports_isolated_profiles() {
            return None;
        }
        if same_profile {
            self.select_agent_profile(provider, profile_id, cx);
            return None;
        }
        if !self.agents.profiles.is_provider_enabled(provider) {
            self.set_error(format!(
                "{} is disabled — enable it in Settings → Agents.",
                provider.display_name()
            ));
            cx.notify();
            return None;
        }

        let profile = self.agents.profiles.profile_by_id(profile_id).cloned();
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

        let Some(binary) = self.resolve_provider_binary(provider) else {
            self.set_error(format!(
                "{} CLI is not installed yet — install it in Settings → Agents.",
                provider.display_name()
            ));
            cx.notify();
            return None;
        };

        if let Err(err) = self
            .agents
            .profiles
            .set_active_profile(provider, profile_id)
        {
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
        if self.agents.active_session == Some(old_id) {
            self.agents.active_session = Some(new_id);
        }
        if self.ai_commit_gen.session_id() == Some(old_id) {
            self.ai_commit_gen = AiCommitGenState::Running(new_id);
        }
    }

    /// Removes a non-default account profile.
    pub(crate) fn delete_agent_profile(&mut self, profile_id: &str, cx: &mut Context<'_, Self>) {
        match self.agents.profiles.remove_profile(profile_id) {
            Ok(_) => {
                self.persist_agent_profiles_async(cx);
                self.set_info("Removed account profile.");
            }
            Err(err) => self.report_error(crate::user_error::ErrorDomain::Agent, &err),
        }
        cx.notify();
    }

    pub(super) fn persist_agent_profiles_async(&self, cx: &mut Context<'_, Self>) {
        let config = self.agents.profiles.clone();
        cx.update_global::<SharedAgentProfiles, _>(|profiles, _| profiles.persist(config));
    }

    pub(super) fn set_agent_provider_enabled(
        &mut self,
        provider: ProviderId,
        enabled: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if self.agents.profiles.set_provider_enabled(provider, enabled) {
            self.reconcile_agent_visibility();
            self.persist_agent_profiles_async(cx);
            cx.notify();
        }
    }

    pub(crate) fn sync_shared_agent_profiles(&mut self, cx: &mut Context<'_, Self>) {
        let profiles = &cx.global::<SharedAgentProfiles>().config;
        let visibility_changed = self
            .agents
            .profiles
            .enabled_providers()
            .ne(profiles.enabled_providers());
        self.agents.profiles.clone_from(profiles);
        if visibility_changed {
            self.reconcile_agent_visibility();
        }
        cx.notify();
    }

    fn reconcile_agent_visibility(&mut self) {
        if self
            .agents
            .archive_filter
            .is_some_and(|provider| !self.agents.profiles.is_provider_enabled(provider))
        {
            self.agents.archive_filter = None;
        }
        let active_is_hidden = self
            .agents
            .active_session
            .and_then(|id| self.agents.session(id))
            .is_some_and(|session| {
                !self
                    .agents
                    .profiles
                    .is_provider_enabled(session.state.provider)
            });
        if active_is_hidden {
            self.agents.option_picker = None;
        }
        if active_is_hidden || self.agents.active_session.is_none() {
            let last_visible = self
                .agents
                .visible_sessions()
                .next_back()
                .map(|s| s.state.local_id);
            self.agents.active_session = last_visible;
        }
    }
}
