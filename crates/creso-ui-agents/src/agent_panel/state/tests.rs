use super::*;

#[test]
fn chat_snapshots_share_completed_messages_and_isolate_later_edits() -> Result<(), &'static str> {
    let mut session = AgentSessionState::new(
        1,
        "chat".into(),
        PathBuf::from("workspace"),
        ProviderId::Codex,
        None,
        None,
        "Example".into(),
    );
    session.push_message(
        ChatMessageRole::Assistant,
        "Completed".into(),
        Vec::new(),
        false,
    );
    let saved = session.to_stored_chat(false);
    let original = saved.messages.first().ok_or("missing saved message")?;
    assert!(Arc::ptr_eq(
        session.messages.first().ok_or("missing live message")?,
        original,
    ));

    session
        .last_message_mut()
        .ok_or("missing live message")?
        .text
        .push('!');
    assert_eq!(original.text, "Completed");
    assert_eq!(session.message_text(original.id), Some("Completed!"));
    Ok(())
}

#[test]
fn stored_chat_restores_message_ids_and_drops_placeholder_remote_id() {
    let mut session = AgentSessionState::new(
        1,
        "chat".into(),
        PathBuf::from("workspace"),
        ProviderId::Codex,
        None,
        Some("model".into()),
        "Example".into(),
    );
    session.remote_session_id = Some("default-thread".into());
    session.push_message(
        ChatMessageRole::Assistant,
        "partial".into(),
        Vec::new(),
        true,
    );
    let mut stored = session.to_stored_chat(false);
    assert_eq!(
        stored.messages.first().map(|message| message.is_streaming),
        Some(false)
    );
    if let Some(message) = stored.messages.first_mut() {
        Arc::make_mut(message).id = 12;
    }

    let mut restored = AgentSessionState::from_stored(2, stored, false);
    assert_eq!(restored.local_id, 2);
    assert_eq!(restored.remote_session_id, None);
    assert_eq!(restored.selected_model.as_deref(), Some("model"));
    assert_eq!(restored.run_state, AgentRunState::Idle);
    assert!(!restored.hub_connected);
    let reply = restored.ensure_streaming_assistant();
    assert_eq!(reply.map(|message| message.id), Some(13));
}

#[test]
fn formats_elapsed_time_with_seconds_or_minutes() {
    assert_eq!(format_elapsed(Duration::from_secs(59)), "59s");
    assert_eq!(format_elapsed(Duration::from_secs(60)), "1:00");
    assert_eq!(format_elapsed(Duration::from_secs(126)), "2:06");
}

#[test]
fn parks_only_idle_connected_sessions_and_preserves_history() {
    let mut session = AgentSessionState::new(
        7,
        "chat".into(),
        PathBuf::from("workspace"),
        ProviderId::Cursor,
        None,
        None,
        "Warm".into(),
    );
    session.hub_connected = true;
    session.run_state = AgentRunState::Idle;
    session.push_message(ChatMessageRole::User, "keep me".into(), Vec::new(), false);
    assert!(session.can_park_subprocess());

    session.run_state = AgentRunState::Working;
    assert!(!session.can_park_subprocess());

    session.run_state = AgentRunState::Idle;
    session.mark_parked();
    assert!(!session.hub_connected);
    assert_eq!(session.run_state, AgentRunState::Idle);
    assert_eq!(session.message_text(1), Some("keep me"));
    assert!(!session.can_park_subprocess());
}

#[test]
fn restarts_before_a_prompt_only_when_nothing_is_lost() {
    let mut session = AgentSessionState::new(
        7,
        "chat".into(),
        PathBuf::from("workspace"),
        ProviderId::Claude,
        None,
        None,
        "Model".into(),
    );
    session.hub_connected = true;
    session.run_state = AgentRunState::Idle;
    assert!(session.can_restart_before_prompt());
    session.push_message(ChatMessageRole::User, "hi".into(), Vec::new(), false);
    // Without the agent's own session, the conversation could not be resumed.
    assert!(!session.can_restart_before_prompt());
    session.remote_session_id = Some("remote".into());
    assert!(session.can_restart_before_prompt());
    session.run_state = AgentRunState::Working;
    assert!(!session.can_restart_before_prompt());

    // Any stop of the agent settles a restart that was due.
    session.run_state = AgentRunState::Idle;
    session.model_restart_due = true;
    session.mark_parked();
    assert!(!session.model_restart_due);
    assert!(!session.can_restart_before_prompt());
}

#[test]
fn account_switch_marks_history_handoff_and_round_trips_through_store() {
    let mut session = AgentSessionState::new(
        3,
        "chat".into(),
        PathBuf::from("workspace"),
        ProviderId::Codex,
        None,
        None,
        "Example".into(),
    );
    session.push_message(
        ChatMessageRole::User,
        "Fix the parser".into(),
        Vec::new(),
        false,
    );
    session.remote_session_id = Some("old-thread".into());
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
    session.adopt_switched_account(9, &profile);
    assert_eq!(session.local_id, 9);
    assert!(session.needs_history_handoff);
    assert_eq!(session.remote_session_id, None);
    assert_eq!(session.profile_id.as_deref(), Some("codex-work"));

    let stored = session.to_stored_chat(false);
    assert!(stored.needs_history_handoff);
    let restored = AgentSessionState::from_stored(11, stored, false);
    assert!(restored.needs_history_handoff);
}

#[test]
fn queued_prompts_are_saved_with_the_chat() {
    let mut session = AgentSessionState::new(
        1,
        "chat".into(),
        PathBuf::from("workspace"),
        ProviderId::Cursor,
        None,
        None,
        "Example".into(),
    );
    assert!(!session.has_persistable_content());
    assert!(session.queue_user_prompt("first".into(), Vec::new(), AgentRunState::Connecting));
    assert!(!session.queue_user_prompt("second".into(), Vec::new(), AgentRunState::Connecting));
    assert!(session.has_persistable_content());

    let stored = session.to_stored_chat(false);
    let texts: Vec<_> = stored
        .queue
        .prompts
        .iter()
        .map(|p| p.text.as_str())
        .collect();
    assert_eq!(texts, ["first", "second"]);
    assert!(stored.queue.resume);
}
