use std::sync::Arc;

use creso_agents::{
    AccountProfile, AgentRunState, ChatMessageRole, LocalSessionId, ProviderId, UsageSnapshot,
};

use super::{AgentSessionState, PlanHandoff};

impl AgentSessionState {
    pub(super) fn reset_for_fresh_session(&mut self) {
        self.remote_session_id = None;
        self.supports_images = None;
        self.models.clear();
        self.config_options.clear();
        self.pending_permission = None;
        self.pending_plan = None;
        self.plan_handoff = PlanHandoff::None;
        self.last_error = None;
        self.needs_history_handoff = self.messages.iter().any(|message| {
            matches!(
                message.role,
                ChatMessageRole::User | ChatMessageRole::Assistant
            ) && !message.text.trim().is_empty()
        });
        if let Some(last) = self.messages.last_mut().filter(|last| last.is_streaming) {
            Arc::make_mut(last).is_streaming = false;
        }
    }

    /// Only switch between turns, once outstanding requests to the old provider are resolved.
    pub(crate) const fn can_switch_provider(&self) -> bool {
        !self.ephemeral
            && !self.rewinding
            && !self.run_state.is_busy()
            && self.pending_permission.is_none()
            && self.pending_plan.is_none()
    }

    /// Keeps the local conversation and makes the selected provider start fresh on demand.
    pub(crate) fn adopt_switched_provider(
        &mut self,
        dormant_id: LocalSessionId,
        provider: ProviderId,
        profile: Option<&AccountProfile>,
        initial_model: Option<String>,
    ) {
        let previous_provider = self.provider;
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
                format!(
                    "Switched from {} to {}.",
                    previous_provider.display_name(),
                    provider.display_name()
                ),
                Vec::new(),
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use creso_agents::ALL_PROVIDERS;

    use super::*;

    fn session(provider: ProviderId) -> AgentSessionState {
        AgentSessionState::new(
            1,
            String::from("chat"),
            PathBuf::from("workspace"),
            provider,
            None,
            Some(String::from("old-model")),
            String::from("Keep this title"),
        )
    }

    #[test]
    fn each_provider_pair_starts_fresh_in_both_directions() {
        for source in ALL_PROVIDERS {
            for target in ALL_PROVIDERS.into_iter().filter(|target| *target != source) {
                let mut chat = session(source);
                chat.run_state = AgentRunState::Idle;
                chat.remote_session_id = Some(String::from("old-session"));
                chat.profile_label = String::from("Old account");
                chat.account_label = Some(String::from("old-account"));
                chat.supports_images = Some(true);
                chat.push_message(
                    ChatMessageRole::User,
                    String::from("Start"),
                    Vec::new(),
                    false,
                );
                let original = chat.messages.clone();
                chat.prompt_queue
                    .enqueue(String::from("Continue"), Vec::new());

                chat.adopt_switched_provider(2, target, None, Some(String::from("target-model")));
                assert_eq!(chat.provider, target);
                assert_eq!(chat.local_id, 2);
                assert_eq!(chat.remote_session_id, None);
                assert_eq!(chat.profile_label, "Default");
                assert_eq!(chat.account_label, None);
                assert_eq!(chat.supports_images, None);
                assert_eq!(chat.selected_model.as_deref(), Some("target-model"));
                assert!(!chat.hub_connected);
                assert!(chat.needs_history_handoff);
                assert_eq!(chat.prompt_queue.len(), 1);
                assert!(
                    chat.messages
                        .iter()
                        .zip(&original)
                        .all(|(a, b)| Arc::ptr_eq(a, b))
                );
                assert_eq!(
                    chat.messages.last().map(|message| message.role),
                    Some(ChatMessageRole::System)
                );

                let mut restored =
                    AgentSessionState::from_stored(3, chat.to_stored_chat(false), false);
                assert_eq!(restored.chat_id, "chat");
                assert_eq!(restored.title, "Keep this title");
                assert_eq!(restored.provider, target);
                assert!(restored.needs_history_handoff);
                restored.remote_session_id = Some(String::from("target-session"));
                restored.needs_history_handoff = false;
                restored.push_message(
                    ChatMessageRole::Assistant,
                    String::from("Made progress"),
                    Vec::new(),
                    false,
                );
                restored.adopt_switched_provider(4, source, None, None);
                assert_eq!(restored.provider, source);
                assert_eq!(restored.remote_session_id, None);
                assert!(restored.needs_history_handoff);
                assert_eq!(restored.messages.len(), 4);
            }
        }
    }

    #[test]
    fn switching_requires_an_inactive_chat_and_empty_chats_need_no_handoff() {
        let mut chat = session(ProviderId::Pi);
        assert!(!chat.can_switch_provider());
        chat.run_state = AgentRunState::Working;
        assert!(!chat.can_switch_provider());
        chat.run_state = AgentRunState::WaitingForApproval;
        assert!(!chat.can_switch_provider());
        chat.run_state = AgentRunState::Idle;
        chat.rewinding = true;
        assert!(!chat.can_switch_provider());
        chat.rewinding = false;
        assert!(chat.can_switch_provider());

        chat.adopt_switched_provider(2, ProviderId::Claude, None, None);
        assert!(!chat.needs_history_handoff);
        assert_eq!(chat.messages.len(), 0);
    }
}
