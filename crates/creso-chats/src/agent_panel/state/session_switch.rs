use crate::words::ChatText;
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
            ChatText::ResumeFailed(self.provider).text(),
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
        self.end_of_agent();
        self.requeue_pending_steers();
        self.steered_turn = None;
        self.models = Arc::default();
        self.config_options = Arc::default();
        self.clear_permissions();
        self.pending_plan = None;
        self.plan_handoff = PlanHandoff::None;
        self.clear_prompt_suggestion();
        self.last_error = None;
        self.usage_limit_continue = None;
        self.end_background_work();
        self.autonomous_notice = None;
        self.handoff_files = super::handoff_files::HandoffFiles::NotCollected;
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

    /// Stamps replies saved before messages remembered their provider with the provider that
    /// wrote them, so a switch does not relabel them with the new provider.
    fn keep_reply_authors(&mut self, provider: ProviderId) {
        for message in self.messages.iter_mut() {
            if message.role == ChatMessageRole::Assistant && message.provider.is_none() {
                Arc::make_mut(message).provider = Some(provider);
            }
        }
    }

    /// Keeps the local conversation and makes the selected provider or account start fresh on
    /// demand.
    pub fn adopt_switched_provider(
        &mut self,
        dormant_id: LocalSessionId,
        provider: ProviderId,
        profile: Option<&AccountProfile>,
        initial_model: Option<String>,
    ) {
        let previous_provider = self.provider;
        let previous_profile = if self.profile_label.trim().is_empty() {
            String::from("Default")
        } else {
            self.profile_label.clone()
        };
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
            let note = if previous_provider == provider {
                ChatText::AccountSwitched {
                    from: previous_profile,
                    to: self.profile_label.clone(),
                }
            } else {
                ChatText::ProviderSwitched {
                    from: previous_provider,
                    to: provider,
                }
            };
            self.push_message(ChatMessageRole::System, note.text(), Vec::new(), false);
        }
    }
}

#[cfg(test)]
mod tests;
