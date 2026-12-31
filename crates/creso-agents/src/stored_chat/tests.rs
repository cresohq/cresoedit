use std::path::Path;

use super::*;
use crate::ChatMessageRole;

fn sample_chat(id: &str, title: &str, cwd: &Path, archived: bool) -> StoredChat {
    StoredChat {
        target: None,
        id: id.to_owned(),
        provider: ProviderId::Antigravity,
        profile_id: None,
        profile_label: String::from("Default"),
        account_label: None,
        use_api_key: None,
        remote_session_id: Some(String::from("remote-1")),
        previous_remote_session_id: None,
        model_id: Some(String::from("gemini-3-pro")),
        title: title.to_owned(),
        title_locked: false,
        marked: false,
        cwd: cwd.to_path_buf(),
        messages: vec![Arc::new(ChatMessage {
            id: 1,
            role: ChatMessageRole::User,
            text: String::from("Hello"),
            thinking: String::new(),
            tool_calls: Vec::new(),
            context_chips: Vec::new(),
            checkpoint: None,
            plan: None,
            is_streaming: false,
            created_at_secs: None,
            provider: None,
            answer_start: None,
        })],
        usage: UsageSnapshot::default(),
        archived,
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
fn target_survives_reload() -> Result<(), serde_json::Error> {
    let mut chat = sample_chat("a", "chat", Path::new("/local"), false);
    chat.target = Some(TargetBinding {
        extension: "test".into(),
        id: "copy".into(),
        name: "Copy".into(),
        location: "/tmp/isolated".into(),
        base: "abc".into(),
    });
    assert_eq!(
        serde_json::from_slice::<StoredChat>(&serde_json::to_vec(&chat)?)?,
        chat
    );
    Ok(())
}

#[test]
fn chat_creation_order_reads_the_id_independently_of_the_provider() {
    assert_eq!(
        chat_creation_order("codex-1700000000-10"),
        Some((1_700_000_000, 10))
    );
    assert_eq!(
        chat_creation_order("antigravity-1700000001-2"),
        Some((1_700_000_001, 2))
    );
    assert_eq!(chat_creation_order("legacy-chat"), None);
}

#[test]
fn clamp_chat_title_trims_and_caps_length() {
    assert_eq!(clamp_chat_title("  hello  "), "hello");
    assert_eq!(clamp_chat_title("   "), "");
    let long = "x".repeat(MAX_CHAT_TITLE_CHARS + 10);
    let clamped = clamp_chat_title(&long);
    assert_eq!(clamped.chars().count(), MAX_CHAT_TITLE_CHARS);
    assert_eq!(clamped, "x".repeat(MAX_CHAT_TITLE_CHARS));
}

/// Chats are data, so on Linux they live under `$XDG_DATA_HOME`, not in `~/.config`.
#[cfg(target_os = "linux")]
#[test]
fn linux_stores_chats_in_the_data_directory() {
    let dir = earlier_chats_dir();
    // Tests are a debug build, which never opens the chats of the installed app.
    assert!(dir.ends_with("cresoedit-dev/agent-chats") || !cfg!(debug_assertions));
    if let (Some(data), Some(config)) = (dirs::data_dir(), dirs::config_dir()) {
        assert!(dir.starts_with(&data));
        assert!(!dir.starts_with(&config));
    }
}

/// Fields that were added later are missing in saved chats.
#[test]
fn chats_without_later_fields_still_load() -> Result<(), Box<dyn std::error::Error>> {
    let chat = sample_chat("a", "chat", Path::new("/local"), false);
    let mut saved = serde_json::to_value(&chat)?;
    let fields = saved.as_object_mut().ok_or("not an object")?;
    assert!(!fields.contains_key("marked") && !fields.contains_key("delegation"));
    fields.remove("opened_at_ms");
    assert_eq!(serde_json::from_value::<StoredChat>(saved)?, chat);
    Ok(())
}

#[test]
fn delegation_switch_is_saved_only_when_on() -> Result<(), Box<dyn std::error::Error>> {
    let mut chat = sample_chat("c1", "Chat", Path::new("/repo"), false);
    let off = serde_json::to_value(&chat)?;
    assert!(off.get("delegation").is_none());
    let loaded: StoredChat = serde_json::from_value(off)?;
    assert!(!loaded.delegation.is_on());
    chat.delegation = crate::ChatDelegation::On;
    let loaded: StoredChat = serde_json::from_value(serde_json::to_value(&chat)?)?;
    assert!(loaded.delegation.is_on());
    Ok(())
}
