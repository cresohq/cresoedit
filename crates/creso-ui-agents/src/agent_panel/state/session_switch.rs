use std::sync::Arc;

use creso_agents::{
    AccountProfile, AgentProfilesConfig, AgentRunState, ChatMessageRole, LocalSessionId,
    ProviderId, UsageSnapshot,
};

use super::{AgentSessionState, PlanHandoff};

impl AgentSessionState {
    /// Whether the chat holds conversation worth handing to a new CLI session.
    pub(crate) fn has_handoff_history(&self) -> bool {
        self.messages.iter().any(|message| {
            matches!(
                message.role,
                ChatMessageRole::User | ChatMessageRole::Assistant
            ) && !message.text.trim().is_empty()
        })
    }

    /// Drops the current remote session, remembering it so it stays reachable.
    pub(super) fn forget_remote_session(&mut self) {
        if let Some(previous) = self.remote_session_id.take() {
            self.previous_remote_session_id = Some(previous);
        }
    }

    /// The CLI could not continue `previous_id` and started a fresh session instead: the chat
    /// hands its conversation to the new session and says so.
    pub fn note_failed_resume(&mut self, previous_id: String) {
        self.previous_remote_session_id = Some(previous_id);
        if !self.has_handoff_history() {
            return;
        }
        self.needs_history_handoff = true;
        self.push_message(
            ChatMessageRole::System,
            tr!(
                "agents.session_switch.could_not_continue_the_earlier",
                provider = self.provider.display_name()
            ),
            Vec::new(),
            false,
        );
    }

    /// The CLI process ended, and with it its background work, wake-up timer, and subagents.
    pub(crate) fn end_background_work(&mut self) {
        self.background.clear();
        creso_agents::stop_orphaned_subagents(&mut self.messages);
    }

    pub(super) fn reset_for_fresh_session(&mut self) {
        self.forget_remote_session();
        self.model_restart = super::ModelRestart::default();
        self.supports_images = None;
        self.supports_steering = false;
        self.requeue_pending_steers();
        self.steered_turn = None;
        self.models.clear();
        self.config_options.clear();
        self.clear_permissions();
        self.pending_plan = None;
        self.plan_handoff = PlanHandoff::None;
        self.last_error = None;
        self.usage_limit_continue = None;
        self.end_background_work();
        self.autonomous_notice = None;
        self.needs_history_handoff = self.has_handoff_history();
        if let Some(last) = self.messages.last_mut().filter(|last| last.is_streaming) {
            Arc::make_mut(last).is_streaming = false;
        }
    }

    /// Moves a chat whose Ollama profile is gone (the setting was turned off) to its provider's
    /// active profile and the workspace's preferred model; its next message starts a fresh
    /// session with the conversation so far. Returns whether the chat changed.
    pub fn leave_vanished_server_profile(&mut self, profiles: &AgentProfilesConfig) -> bool {
        if !profiles.has_vanished_server_profile(self.provider, self.profile_id.as_deref()) {
            return false;
        }
        let profile = profiles.active_profile(self.provider);
        self.apply_profile(profile);
        if profile.is_none() {
            self.profile_label = String::from("Default");
        }
        self.selected_model = profiles
            .preferred_model_for_workspace(&self.cwd, self.provider)
            .map(ToOwned::to_owned);
        self.reset_for_fresh_session();
        true
    }

    /// Only switch between turns, once outstanding requests to the old provider are resolved.
    pub const fn can_switch_provider(&self) -> bool {
        !self.ephemeral && self.can_switch_account()
    }

    /// Only change the account between turns, with nothing pending and no rewind running.
    pub const fn can_switch_account(&self) -> bool {
        !self.rewinding
            && !self.run_state.is_busy()
            && self.pending_permission.is_none()
            && self.pending_plan.is_none()
    }

    /// Stamps replies saved before messages remembered their provider with the provider that
    /// wrote them, so a switch does not relabel them with the new provider.
    fn keep_reply_authors(&mut self, provider: ProviderId) {
        for message in &mut self.messages {
            if message.role == ChatMessageRole::Assistant && message.provider.is_none() {
                Arc::make_mut(message).provider = Some(provider);
            }
        }
    }

    /// Keeps the local conversation and makes the selected provider start fresh on demand.
    pub fn adopt_switched_provider(
        &mut self,
        dormant_id: LocalSessionId,
        provider: ProviderId,
        profile: Option<&AccountProfile>,
        initial_model: Option<String>,
    ) {
        let previous_provider = self.provider;
        self.keep_reply_authors(previous_provider);
        self.local_id = dormant_id;
        self.provider = provider;
        self.apply_profile(profile);
        if profile.is_none() {
            self.profile_label = String::from("Default");
        }
        self.account_label = profile.and_then(|profile| profile.account_hint.clone());
        self.selected_model = initial_model;
        self.usage = UsageSnapshot::default();
        self.reset_for_fresh_session();
        self.hub_connected = false;
        self.run_state = AgentRunState::Idle;
        self.turn_started_at = None;
        self.last_turn_duration = None;
        self.send_now = None;
        self.text_needs_break = false;

        if !self.messages.is_empty() {
            self.push_message(
                ChatMessageRole::System,
                tr!(
                    "agents.session_switch.switched_from_to",
                    previous_provider = previous_provider.display_name(),
                    provider = provider.display_name()
                ),
                Vec::new(),
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests;
