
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

            let mut restored = AgentSessionState::from_stored(3, chat.to_stored_chat(false), false);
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
