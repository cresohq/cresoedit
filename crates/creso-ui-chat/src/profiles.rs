//! Account profiles and agent policy settings.

use creso_chats_client::copy::ChatKey;
use creso_chats_client::protocol::{Answer, ChatAction, Command};
use creso_ui_agents::chats::{self, Answered};
use std::path::PathBuf;

use creso_agents::{AgentProfilesConfig, ApprovalMode, PermissionRequest, ProviderId};
use creso_kit::{BorrowAppContext, Window};

use super::event_ui::Asking;
use super::{Chat, ChatContext};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

impl Chat {
    /// Sets the tool approval mode for the active workspace (`Ask`, `Auto`, or `AutoApprove`)
    /// and persists it.
    pub(crate) fn set_agent_approval_mode(&mut self, mode: ApprovalMode, cx: &mut ChatContext<'_>) {
        if self.is_away(cx) {
            // The other computer decides, and tells the mode it has then.
            let project = self.bound_agent_cwd(cx);
            cx.ask(
                Command::ApprovalMode { project, mode },
                |this, answer, cx| {
                    if let Err(error) = answer {
                        this.set_error(error.text());
                        cx.notify();
                    }
                },
            );
            return;
        }
        let workspace_cwd = self.active_agent_cwd();
        self.update_agent_state(cx, |agents| {
            agents
                .profiles
                .set_approval_mode_for_workspace(&workspace_cwd, mode);
        });
        self.persist_agent_profiles_async(cx);
        let project = self.bound_agent_cwd(cx);
        chats::tell(Command::ApprovalMode { project, mode }, cx);
        self.set_info(tr!(
            "agents.profiles.agent_approval_mode",
            mode = creso_i18n::library_text(mode.display_name())
        ));

        // Immediately approve waiting permission requests in this workspace allowed by the policy.
        if matches!(mode, ApprovalMode::Auto | ApprovalMode::AutoApprove) {
            let pending: Vec<(ChatKey, PathBuf, PermissionRequest)> =
                self.agent_runtime(cx).map_or_default(|rt| {
                    rt.chats
                        .iter()
                        .filter(|s| s.approval.is_none())
                        .filter_map(|s| {
                            s.pending_permission
                                .clone()
                                .map(|req| (s.chat_key, s.cwd.clone(), req))
                        })
                        .collect()
                });
            for (chat_key, cwd, req) in pending {
                let allowed = req.can_auto_approve(mode, Some(&cwd));
                if allowed && let Some(opt_id) = req.auto_approve_option() {
                    self.respond_agent_permission(
                        &Asking::Open(chat_key),
                        req.request_id,
                        opt_id,
                        cx,
                    );
                }
            }
        }
        cx.notify();
    }

    /// An approval mode picked in a chat's dropdown; a Claude chat in plan mode also leaves it.
    /// It counts for the whole project, or only for a chat that has a mode of its own.
    pub(crate) fn choose_agent_approval_mode(
        &mut self,
        chat_key: ChatKey,
        mode: ApprovalMode,
        leave_plan: bool,
        cx: &mut ChatContext<'_>,
    ) {
        let chat = self.agent_session(chat_key, cx);
        if chat.is_some_and(|chat| chat.approval.is_some()) {
            cx.act_or_say(chat_key, ChatAction::OwnApproval { mode });
            return;
        }
        self.set_agent_approval_mode(mode, cx);
        if leave_plan {
            Chat::set_claude_plan_mode(chat_key, false, cx);
        }
    }

    /// Turns plan mode of the Claude chat `chat_key` on or off.
    pub(crate) fn set_claude_plan_mode(chat_key: ChatKey, plan: bool, cx: &mut ChatContext<'_>) {
        cx.act_or_say(chat_key, ChatAction::PlanMode { plan });
    }

    /// Enables or disables outbound network for Codex workspace-write sandboxes.
    pub fn set_codex_network_access(&mut self, enabled: bool, cx: &mut ChatContext<'_>) {
        self.update_agent_state(cx, |agents| agents.profiles.codex_network_access = enabled);
        self.persist_agent_profiles_async(cx);
        chats::tell(Command::CodexNetwork { enabled }, cx);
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
        chat_key: ChatKey,
        profile_id: &str,
        cx: &mut ChatContext<'_>,
    ) {
        let profile_id = profile_id.to_owned();
        let action = ChatAction::SwitchAccount { profile_id };
        cx.act(chat_key, action, move |this, answer, cx| {
            match answer {
                Ok(Answer::Account {
                    label,
                    switched: true,
                }) => this.set_info(tr!(
                    "agents.profiles.switched_this_chat_to_conversation",
                    label
                )),
                Ok(Answer::Account { label, .. }) => {
                    let provider = this
                        .agent_session(chat_key, cx)
                        .map_or("agent", |session| session.provider.display_name());
                    this.set_info(tr!(
                        "agents.profiles.active_account_set_to",
                        provider,
                        label
                    ));
                }
                Ok(_) => return,
                Err(error) => this.set_error(error.text()),
            }
            cx.notify();
        });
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
                let profile_id = profile_id.to_owned();
                chats::tell(Command::ResetAccount { profile_id }, cx);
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

    /// Runs the chat `chat_key` on the stored API key or on its account's sign-in. Picking the
    /// key while it is not known to be stored reads the store off the UI thread first.
    pub(crate) fn choose_chat_api_key(
        chat_key: ChatKey,
        use_api_key: bool,
        cx: &mut ChatContext<'_>,
    ) {
        let use_key = use_api_key;
        cx.act(
            chat_key,
            ChatAction::UseApiKey { use_key },
            move |this, answer, cx| {
                this.report_chat_api_key(use_api_key, answer, cx);
            },
        );
    }

    fn report_chat_api_key(
        &mut self,
        use_api_key: bool,
        result: Answered,
        cx: &mut ChatContext<'_>,
    ) {
        match result {
            Ok(Answer::Changed(true)) => self.set_info(if use_api_key {
                tr!("agents.profiles.this_chat_now_uses_the_stored")
            } else {
                tr!("agents.profiles.this_chat_now_uses_the_accounts")
            }),
            Ok(_) => return,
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
        if self.agent_state(cx).archive_filter.is_some_and(|provider| {
            let profiles = self.agent_state(cx).chat_profiles(cx);
            !profiles.is_provider_enabled(provider)
        }) {
            self.update_agent_state(cx, |agents| agents.archive_filter = None);
        }
        let active_is_hidden =
            self.agent_state(cx)
                .active_chat_id
                .as_deref()
                .is_some_and(|chat_id| {
                    self.agent_runtime(cx)
                        .and_then(|rt| rt.chat_by_id(chat_id))
                        .is_some_and(|session| {
                            !self
                                .agent_state(cx)
                                .chat_profiles(cx)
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
