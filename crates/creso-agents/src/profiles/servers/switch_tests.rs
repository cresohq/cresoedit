//! Chats moving between Ollama and other profiles: account switches and a vanished profile.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;
use std::sync::Arc;

use crate::stored_chat::StoredPromptQueue;
use crate::{
    AccountProfile, AgentProfilesConfig, ChatMessage, ChatMessageRole, ChatProfile,
    ChatStartOptions, ProviderId, StoredChat, UsageSnapshot,
};

const CWD: &str = "/nonexistent/creso-ollama-switch";

fn effort(value: &str) -> BTreeMap<String, String> {
    BTreeMap::from([("reasoning_effort".to_owned(), value.to_owned())])
}

fn config_with_preferences() -> AgentProfilesConfig {
    let mut config = AgentProfilesConfig::default();
    config.set_ollama_enabled(true);
    config.set_preferred_model(ProviderId::Codex, "gpt-cloud");
    config.set_preferred_config(ProviderId::Codex, "reasoning_effort", "high");
    config
}

fn profile(config: &AgentProfilesConfig, id: &str) -> Result<AccountProfile, Box<dyn Error>> {
    config
        .profile_by_id(id)
        .cloned()
        .ok_or_else(|| format!("missing profile {id}").into())
}

fn start(model: &str, effort_value: &str) -> ChatStartOptions {
    ChatStartOptions {
        model: Some(model.to_owned()),
        config: effort(effort_value),
    }
}

#[test]
fn leaving_ollama_starts_on_the_preferred_model_and_config() -> Result<(), Box<dyn Error>> {
    let config = config_with_preferences();
    let to = profile(&config, "codex-default")?;
    let next = config.account_switch_start(
        Path::new(CWD),
        ProviderId::Codex,
        Some("codex:ollama"),
        &to,
        start("qwen3:0.6b", "medium"),
    );
    assert_eq!(next.model.as_deref(), Some("gpt-cloud"));
    assert_eq!(next.config, effort("high"));
    Ok(())
}

#[test]
fn leaving_a_vanished_server_profile_also_starts_fresh() -> Result<(), Box<dyn Error>> {
    let mut config = config_with_preferences();
    config.set_ollama_enabled(false);
    let to = profile(&config, "codex-default")?;
    let next = config.account_switch_start(
        Path::new(CWD),
        ProviderId::Codex,
        Some("codex:ollama"),
        &to,
        start("qwen3:0.6b", "medium"),
    );
    assert_eq!(next.config, effort("high"));
    Ok(())
}

#[test]
fn entering_ollama_drops_the_cloud_values() -> Result<(), Box<dyn Error>> {
    let config = config_with_preferences();
    let to = profile(&config, "codex:ollama")?;
    let next = config.account_switch_start(
        Path::new(CWD),
        ProviderId::Codex,
        Some("codex-default"),
        &to,
        start("gpt-cloud", "low"),
    );
    // The Ollama chat picks its model from the installed ones.
    assert_eq!(next.model, None);
    assert_eq!(next.config, effort("high"));
    Ok(())
}

#[test]
fn switching_between_cloud_accounts_keeps_the_chat_values() -> Result<(), Box<dyn Error>> {
    let config = config_with_preferences();
    let to = profile(&config, "codex-default")?;
    for from in [Some("codex-work"), None] {
        let next = config.account_switch_start(
            Path::new(CWD),
            ProviderId::Codex,
            from,
            &to,
            start("gpt-other", "low"),
        );
        assert_eq!(next, start("gpt-other", "low"));
    }
    Ok(())
}

#[test]
fn a_vanished_server_profile_resolves_to_the_active_profile() {
    let mut config = AgentProfilesConfig::default();
    config.set_ollama_enabled(true);
    config.set_ollama_enabled(false);
    for provider in [ProviderId::Codex, ProviderId::Claude, ProviderId::OpenCode] {
        let id = crate::ollama_profile_id(provider);
        assert!(config.has_vanished_server_profile(provider, Some(&id)));
        assert_eq!(
            config.resolve_chat_profile(provider, Some(&id)),
            ChatProfile::Use(config.active_profile(provider))
        );
    }
    // Another provider's Ollama ID or a removed isolated profile stays missing.
    assert!(!config.has_vanished_server_profile(ProviderId::Codex, Some("claude:ollama")));
    assert_eq!(
        config.resolve_chat_profile(ProviderId::Codex, Some("claude:ollama")),
        ChatProfile::Missing
    );
}

#[test]
fn a_chat_never_leaves_a_server_that_lacks_the_api_for_the_cloud() -> Result<(), Box<dyn Error>> {
    let mut config = AgentProfilesConfig::default();
    let id = config.save_custom_server(None, "Box", "box:1234")?;
    let check = crate::ServerCheck {
        models: Vec::new(),
        responses_api: Some(false),
        messages_api: Some(false),
    };
    config.set_custom_server_apis(&id, "http://box:1234/v1", &check);
    for provider in [ProviderId::Claude, ProviderId::Codex] {
        let profile_id = crate::custom_server_profile_id(provider, &id);
        let profile = Some(profile_id.as_str());
        assert!(config.profile_by_id(&profile_id).is_none());
        assert!(!config.has_vanished_server_profile(provider, profile));
        assert_eq!(
            config.resolve_chat_profile(provider, profile),
            ChatProfile::Missing
        );
        assert_eq!(
            config
                .unsupported_custom_server(provider, profile)
                .map(|server| server.name.as_str()),
            Some("Box")
        );
    }

    // Removing the server is the user's own decision and moves its chats, as before.
    config.remove_custom_server(&id);
    assert!(config.has_vanished_server_profile(ProviderId::Claude, Some("claude:server-box")));
    Ok(())
}

fn message(role: ChatMessageRole, text: &str) -> Arc<ChatMessage> {
    Arc::new(ChatMessage {
        id: 1,
        role,
        text: text.to_owned(),
        thinking: String::new(),
        tool_calls: Vec::new(),
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: false,
        created_at_secs: None,
        provider: None,
        answer_start: None,
    })
}

fn ollama_chat(provider: ProviderId, messages: Vec<Arc<ChatMessage>>) -> StoredChat {
    StoredChat {
        target: None,
        id: String::from("chat-1"),
        provider,
        profile_id: Some(crate::ollama_profile_id(provider)),
        profile_label: String::from("Ollama"),
        account_label: None,
        use_api_key: None,
        remote_session_id: Some(String::from("remote-1")),
        previous_remote_session_id: None,
        model_id: Some(String::from("ollama/qwen3:0.6b")),
        title: String::from("Chat"),
        title_locked: false,
        marked: false,
        cwd: Path::new(CWD).to_path_buf(),
        messages,
        usage: UsageSnapshot::default(),
        archived: false,
        needs_history_handoff: false,
        cancelled_wakeup_secs: None,
        setup_result: None,
        queue: StoredPromptQueue::default(),
        turn_running: false,
        updated_at_secs: 0,
        opened_at_ms: 0,
        delegation: crate::ChatDelegation::Off,
        approval: None,
        imported_from: None,
    }
}

#[test]
fn a_stored_chat_leaves_its_vanished_server_profile() {
    let mut config = AgentProfilesConfig::default();
    config.set_preferred_model(ProviderId::OpenCode, "anthropic/sonnet");
    let mut chat = ollama_chat(
        ProviderId::OpenCode,
        vec![message(ChatMessageRole::User, "Hello")],
    );
    assert!(config.leave_vanished_server_profile(&mut chat));
    assert_eq!(chat.profile_id.as_deref(), Some("opencode-default"));
    assert_eq!(chat.profile_label, "Default");
    assert_eq!(chat.model_id.as_deref(), Some("anthropic/sonnet"));
    assert_eq!(chat.remote_session_id, None);
    assert_eq!(chat.previous_remote_session_id.as_deref(), Some("remote-1"));
    assert!(chat.needs_history_handoff);
    // Done once: the chat now uses a profile that exists.
    assert!(!config.leave_vanished_server_profile(&mut chat));
}

#[test]
fn a_chat_without_conversation_needs_no_handoff() {
    let config = AgentProfilesConfig::default();
    let mut chat = ollama_chat(
        ProviderId::Codex,
        vec![message(ChatMessageRole::System, "Switched")],
    );
    assert!(config.leave_vanished_server_profile(&mut chat));
    assert_eq!(chat.model_id, None);
    assert!(!chat.needs_history_handoff);
}

#[test]
fn a_chat_on_an_existing_profile_stays_as_it_is() {
    let mut config = AgentProfilesConfig::default();
    config.set_ollama_enabled(true);
    let mut chat = ollama_chat(ProviderId::Claude, Vec::new());
    let before = chat.clone();
    assert!(!config.leave_vanished_server_profile(&mut chat));
    assert_eq!(chat, before);

    let config = AgentProfilesConfig::default();
    chat.profile_id = Some(String::from("claude-default"));
    assert!(!config.leave_vanished_server_profile(&mut chat));
}

#[test]
fn models_do_not_carry_over_between_servers() -> Result<(), Box<dyn Error>> {
    let mut config = config_with_preferences();
    config.save_custom_server(None, "One", "one:1234")?;
    config.save_custom_server(None, "Two", "two:1234")?;
    let provider = ProviderId::Codex;
    let switch = |from: &str, to: &str| -> Result<ChatStartOptions, Box<dyn Error>> {
        let to = profile(&config, to)?;
        let current = start("local", "low");
        Ok(config.account_switch_start(Path::new(CWD), provider, Some(from), &to, current))
    };
    for (from, to) in [
        ("codex:server-one", "codex:server-two"),
        ("codex:ollama", "codex:server-one"),
        ("codex-default", "codex:server-one"),
    ] {
        assert_eq!(switch(from, to)?.model, None, "{from} → {to}");
    }
    assert_eq!(
        switch("codex:server-one", "codex:server-one")?,
        start("local", "low")
    );
    assert_eq!(
        switch("codex:server-one", "codex-default")?
            .model
            .as_deref(),
        config.preferred_model_for_workspace(Path::new(CWD), provider)
    );
    Ok(())
}
