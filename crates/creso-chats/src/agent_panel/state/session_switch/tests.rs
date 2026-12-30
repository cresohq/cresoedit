use crate::context::Clock;
use std::path::PathBuf;
use std::time::Instant;

use creso_agents::{ALL_PROVIDERS, AgentEvent, ApprovalMode};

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

fn connected(resume_failed: Option<&str>) -> AgentEvent {
    AgentEvent::Connected {
        local_id: 1,
        remote_session_id: String::from("new-thread"),
        models: Vec::new(),
        config_options: Vec::new(),
        account_label: None,
        supports_images: true,
        supports_steering: true,
        resume_failed: resume_failed.map(ToOwned::to_owned),
    }
}

fn reduce(chat: &mut AgentSessionState, event: AgentEvent) {
    crate::agent_panel::events::reduce_agent_event(
        Some(chat),
        event,
        ApprovalMode::Ask,
        None,
        Clock::system(),
    );
}

#[test]
fn failed_resume_hands_the_conversation_to_the_new_session() {
    let mut chat = session(ProviderId::Codex);
    chat.remote_session_id = Some(String::from("old-thread"));
    chat.push_message(
        ChatMessageRole::User,
        String::from("Earlier question"),
        Vec::new(),
        false,
    );

    reduce(&mut chat, connected(Some("old-thread")));
    assert_eq!(chat.remote_session_id.as_deref(), Some("new-thread"));
    assert_eq!(
        chat.previous_remote_session_id.as_deref(),
        Some("old-thread")
    );
    assert!(chat.needs_history_handoff);
    let notice = chat
        .messages
        .last()
        .map(|message| (message.role, message.text.clone()));
    assert!(
        notice.is_some_and(|(role, text)| role == ChatMessageRole::System
            && text.starts_with("Codex could not continue the earlier conversation"))
    );

    let stored = chat.to_stored_chat(false);
    assert_eq!(
        stored.previous_remote_session_id.as_deref(),
        Some("old-thread")
    );
    assert!(stored.needs_history_handoff);
    let restored = AgentSessionState::from_stored(2, stored, false);
    assert_eq!(
        restored.previous_remote_session_id.as_deref(),
        Some("old-thread")
    );
}

#[test]
fn resumed_or_empty_chats_need_no_handoff_or_notice() {
    let mut resumed = session(ProviderId::Claude);
    resumed.push_message(ChatMessageRole::User, String::from("Hi"), Vec::new(), false);
    reduce(&mut resumed, connected(None));
    assert!(!resumed.needs_history_handoff);
    assert_eq!(resumed.previous_remote_session_id, None);
    assert_eq!(resumed.messages.len(), 1);

    let mut empty = session(ProviderId::Claude);
    reduce(&mut empty, connected(Some("old-thread")));
    assert!(!empty.needs_history_handoff);
    assert_eq!(empty.messages.len(), 0);
    assert_eq!(
        empty.previous_remote_session_id.as_deref(),
        Some("old-thread")
    );
}

#[test]
fn a_fresh_session_remembers_the_replaced_remote_session() {
    let profile = AccountProfile {
        id: String::from("codex-work"),
        provider: ProviderId::Codex,
        label: String::from("Work"),
        account_hint: None,
        config_dir: None,
        is_default: false,
        use_api_key: false,
        ollama: None,
        custom_server: None,
    };
    let mut chat = session(ProviderId::Codex);
    chat.remote_session_id = Some(String::from("old-thread"));
    chat.adopt_switched_account(2, &profile, Instant::now());
    assert_eq!(chat.remote_session_id, None);
    assert_eq!(
        chat.previous_remote_session_id.as_deref(),
        Some("old-thread")
    );

    // A second fresh start without a remote session keeps the remembered one.
    chat.mark_account_switch_failed(&profile, "offline");
    assert_eq!(
        chat.previous_remote_session_id.as_deref(),
        Some("old-thread")
    );
}

#[test]
fn a_chat_leaves_its_vanished_server_profile() {
    let mut profiles = AgentProfilesConfig::default();
    profiles.set_preferred_model(ProviderId::Claude, "sonnet");
    let mut chat = session(ProviderId::Claude);
    chat.profile_id = Some(creso_agents::ollama_profile_id(ProviderId::Claude));
    chat.profile_label = String::from("Ollama");
    chat.remote_session_id = Some(String::from("ollama-session"));
    chat.push_message(ChatMessageRole::User, String::from("Hi"), Vec::new(), false);

    assert!(chat.leave_vanished_server_profile(&profiles));
    assert_eq!(chat.profile_id.as_deref(), Some("claude-default"));
    assert_eq!(chat.profile_label, "Default");
    assert_eq!(chat.selected_model.as_deref(), Some("sonnet"));
    assert_eq!(chat.remote_session_id, None);
    assert_eq!(
        chat.previous_remote_session_id.as_deref(),
        Some("ollama-session")
    );
    assert!(chat.needs_history_handoff);
    assert!(!chat.leave_vanished_server_profile(&profiles));
}

#[test]
fn a_chat_keeps_an_ollama_profile_that_exists() {
    let mut profiles = AgentProfilesConfig::default();
    profiles.set_ollama_enabled(true);
    let mut chat = session(ProviderId::OpenCode);
    chat.profile_id = Some(creso_agents::ollama_profile_id(ProviderId::OpenCode));
    assert!(!chat.leave_vanished_server_profile(&profiles));
    assert_eq!(chat.selected_model.as_deref(), Some("old-model"));
}

#[test]
fn accounts_switch_at_the_same_moments_as_providers_even_in_ephemeral_chats() {
    let mut chat = session(ProviderId::Claude);
    chat.run_state = AgentRunState::Error;
    assert!(chat.can_switch_account());
    chat.rewinding = true;
    assert!(!chat.can_switch_account());
    chat.rewinding = false;
    chat.run_state = AgentRunState::Connecting;
    assert!(!chat.can_switch_account());
    chat.run_state = AgentRunState::Idle;
    chat.ephemeral = true;
    assert!(chat.can_switch_account());
    assert!(!chat.can_switch_provider());
}

#[test]
fn a_switch_keeps_earlier_reply_authors() {
    let mut chat = session(ProviderId::Codex);
    chat.push_message(ChatMessageRole::User, String::from("Hi"), Vec::new(), false);
    chat.push_message(
        ChatMessageRole::Assistant,
        String::from("Codex reply"),
        Vec::new(),
        false,
    );
    chat.adopt_switched_provider(2, ProviderId::Claude, None, None);
    chat.push_message(
        ChatMessageRole::Assistant,
        String::from("Claude reply"),
        Vec::new(),
        false,
    );
    chat.adopt_switched_provider(3, ProviderId::Grok, None, None);

    let restored = AgentSessionState::from_stored(4, chat.to_stored_chat(true), false);
    let authors: Vec<_> = restored
        .messages
        .iter()
        .filter(|message| message.role == ChatMessageRole::Assistant)
        .map(|message| message.author_provider(restored.provider))
        .collect();
    assert_eq!(authors, [ProviderId::Codex, ProviderId::Claude]);
    assert!(
        restored
            .messages
            .iter()
            .filter(|message| message.role != ChatMessageRole::Assistant)
            .all(|message| message.provider.is_none())
    );
}

#[test]
fn a_switch_stamps_replies_saved_without_an_author() {
    let mut chat = session(ProviderId::Codex);
    chat.push_message(
        ChatMessageRole::Assistant,
        String::from("Old reply"),
        Vec::new(),
        false,
    );
    if let Some(last) = chat.messages.last_mut() {
        Arc::make_mut(last).provider = None;
    }
    assert_eq!(
        chat.messages
            .last()
            .map(|message| message.author_provider(chat.provider)),
        Some(ProviderId::Codex)
    );
    chat.adopt_switched_provider(2, ProviderId::Claude, None, None);
    assert_eq!(
        chat.messages.first().and_then(|message| message.provider),
        Some(ProviderId::Codex)
    );
}

#[test]
fn switching_account_on_same_provider_records_account_note_and_keeps_reply_authors() {
    let personal = AccountProfile {
        id: String::from("claude-personal"),
        provider: ProviderId::Claude,
        label: String::from("Personal"),
        account_hint: Some(String::from("me@home")),
        config_dir: None,
        is_default: true,
        use_api_key: false,
        ollama: None,
        custom_server: None,
    };
    let work = AccountProfile {
        id: String::from("claude-work"),
        provider: ProviderId::Claude,
        label: String::from("Work"),
        account_hint: Some(String::from("me@work")),
        config_dir: None,
        is_default: false,
        use_api_key: false,
        ollama: None,
        custom_server: None,
    };
    let mut chat = session(ProviderId::Claude);
    chat.apply_profile(Some(&personal));
    chat.remote_session_id = Some(String::from("claude-thread"));
    chat.push_message(
        ChatMessageRole::User,
        String::from("Work on #793"),
        Vec::new(),
        false,
    );
    chat.push_message(
        ChatMessageRole::Assistant,
        String::from("Started"),
        Vec::new(),
        false,
    );
    if let Some(last) = chat.messages.last_mut() {
        Arc::make_mut(last).provider = None;
    }

    chat.adopt_switched_provider(
        2,
        ProviderId::Claude,
        Some(&work),
        Some(String::from("sonnet")),
    );
    assert_eq!(chat.provider, ProviderId::Claude);
    assert_eq!(chat.profile_id.as_deref(), Some("claude-work"));
    assert_eq!(chat.profile_label, "Work");
    assert_eq!(chat.selected_model.as_deref(), Some("sonnet"));
    assert_eq!(chat.remote_session_id, None);
    assert_eq!(
        chat.previous_remote_session_id.as_deref(),
        Some("claude-thread")
    );
    assert!(chat.needs_history_handoff);
    assert_eq!(
        chat.messages.get(1).and_then(|message| message.provider),
        Some(ProviderId::Claude)
    );
    let note = chat.messages.last().map(|m| (m.role, m.text.as_str()));
    assert_eq!(
        note,
        Some((
            ChatMessageRole::System,
            "Switched account from Personal to Work."
        ))
    );
}
