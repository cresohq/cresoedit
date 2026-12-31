mod folder_move;
mod foreign;
mod mark;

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
fn workspace_chats_isolate_projects_and_support_archive_restore_delete()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let store_dir = root.path().join("store");
    let project_a = root.path().join("proj-a");
    let project_b = root.path().join("proj-b");
    fs::create_dir_all(&project_a)?;
    fs::create_dir_all(&project_b)?;

    let mut store_a = WorkspaceChatStore::load_from(&store_dir, &project_a);
    let chat = sample_chat("agy-1", "Fix parser", &project_a, false);
    store_a.upsert(StoredChat {
        id: String::from("unused-tab"),
        messages: Vec::new(),
        ..chat.clone()
    });
    store_a.upsert(chat);
    assert!(store_a.archive("agy-1"));
    store_a.save_to(&store_dir, &project_a)?;

    // Archive file exists and active file stays clean of archived chats.
    assert!(WorkspaceChatStore::archive_path_for(&store_dir, &project_a).exists());

    let store_b = WorkspaceChatStore::load_from(&store_dir, &project_b);
    assert_eq!(store_b.chats.len(), 0);

    let mut reloaded_a = WorkspaceChatStore::load_from(&store_dir, &project_a);
    assert_eq!(reloaded_a.archived_chats().len(), 1);
    assert_eq!(reloaded_a.active_chats().len(), 0);
    assert_eq!(
        reloaded_a
            .archived_chats()
            .first()
            .map(|chat| chat.title.clone()),
        Some(String::from("Fix parser"))
    );
    let entry = reloaded_a
        .archived_chat("agy-1")
        .ok_or("missing archive")?
        .clone();
    let restored = entry.load_from(&store_dir, &project_a)?;
    assert_eq!(restored.messages.len(), 1);
    assert_eq!(restored.model_id.as_deref(), Some("gemini-3-pro"));
    assert!(reloaded_a.restore(&entry, restored));
    assert_eq!(reloaded_a.archived_chats().len(), 0);

    assert!(reloaded_a.archive("agy-1"));
    assert!(reloaded_a.delete_permanently("agy-1"));
    assert_eq!(reloaded_a.chats.len(), 0);
    reloaded_a.save_to(&store_dir, &project_a)?;
    // The empty index records that any legacy data has already been migrated.
    assert_eq!(
        fs::read_dir(archive::transcript_directory(&store_dir, &project_a))?.count(),
        0
    );

    let mut reloaded_a = WorkspaceChatStore::load_from(&store_dir, &project_a);
    assert_eq!(reloaded_a.next_chat_title(), "#1");
    assert_eq!(reloaded_a.next_chat_title(), "#2");
    Ok(())
}

#[test]
fn active_updates_skip_cloning_and_rewriting_archive_file() -> Result<(), Box<dyn std::error::Error>>
{
    let root = tempfile::tempdir()?;
    let store_dir = root.path().join("store");
    let project = root.path().join("proj");
    fs::create_dir_all(&project)?;

    let mut store = WorkspaceChatStore::default();
    store.upsert(sample_chat("arch-1", "#1", &project, true));
    store.upsert(sample_chat("act-1", "#2", &project, false));

    let first = store.take_persist_snapshot();
    assert!(first.includes_archive());
    first.save_to(&store_dir, &project)?;

    let archive_path = WorkspaceChatStore::archive_path_for(&store_dir, &project);
    let active_path = WorkspaceChatStore::store_path_for(&store_dir, &project);
    assert!(archive_path.exists());
    assert!(active_path.exists());

    // Mutate only the active chat: snapshot must not carry or touch archived chats.
    let mut updated_active = sample_chat("act-1", "#2", &project, false);
    Arc::make_mut(
        updated_active
            .messages
            .first_mut()
            .ok_or("missing sample message")?,
    )
    .text = String::from("Streamed active update");
    store.upsert(updated_active);

    let active_only = store.take_persist_snapshot();
    assert!(!active_only.includes_archive());

    // Replace archive file with a sentinel to prove active-only save does not rewrite it.
    let sentinel = fs::read(&archive_path)?;
    active_only.save_to(&store_dir, &project)?;
    assert_eq!(fs::read(&archive_path)?, sentinel);

    let active_raw = fs::read_to_string(&active_path)?;
    assert!(!active_raw.contains("arch-1"));
    assert!(active_raw.contains("Streamed active update"));

    let reloaded = WorkspaceChatStore::load_from(&store_dir, &project);
    assert_eq!(reloaded.active_chats().len(), 1);
    assert_eq!(reloaded.archived_chats().len(), 1);
    assert!(!reloaded.has_pending_archive_write());
    Ok(())
}

#[test]
fn legacy_combined_file_migrates_seamlessly_to_split_archive()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let store_dir = root.path().join("store");
    let project = root.path().join("proj");
    fs::create_dir_all(&store_dir)?;
    fs::create_dir_all(&project)?;

    // Write a legacy v1 combined file containing both active and archived chats.
    let legacy = WorkspaceChatStore {
        schema_version: SCHEMA_VERSION,
        chats: vec![
            sample_chat("legacy-active", "#5", &project, false),
            sample_chat("legacy-archived", "#4", &project, true),
        ],
        last_chat_number: 5,
        ..WorkspaceChatStore::default()
    };
    let active_path = WorkspaceChatStore::store_path_for(&store_dir, &project);
    let archive_path = WorkspaceChatStore::archive_path_for(&store_dir, &project);
    fs::write(&active_path, serde_json::to_string_pretty(&legacy)?)?;
    assert!(!archive_path.exists());

    // Loading flags the pending split migration without losing either chat.
    let mut loaded = WorkspaceChatStore::load_from(&store_dir, &project);
    assert!(loaded.has_pending_archive_write());
    assert_eq!(loaded.active_chats().len(), 1);
    assert_eq!(loaded.archived_chats().len(), 1);

    let snap = loaded.take_persist_snapshot();
    assert!(!snap.includes_archive());
    snap.save_to(&store_dir, &project)?;
    assert!(archive_path.exists());
    assert!(!fs::read_to_string(&active_path)?.contains("legacy-archived"));
    assert!(fs::read_to_string(&archive_path)?.contains("legacy-archived"));

    // Subsequent load sees the split layout and requires no further archive migration.
    let reloaded = WorkspaceChatStore::load_from(&store_dir, &project);
    assert!(!reloaded.has_pending_archive_write());
    assert_eq!(reloaded.active_chats().len(), 1);
    assert_eq!(reloaded.archived_chats().len(), 1);
    Ok(())
}

#[test]
fn large_archive_loads_without_opening_any_transcript() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let project = directory.path();
    let store_dir = project.join("store");
    let mut store = WorkspaceChatStore::default();
    for index in 0..140 {
        let mut chat = sample_chat(
            &format!("arch-{index}"),
            &format!("#{index}"),
            project,
            true,
        );
        Arc::make_mut(chat.messages.first_mut().ok_or("missing sample message")?).text =
            format!("Transcript {index}: {}", "a".repeat(32 * 1024));
        store.upsert(chat);
    }
    let entry = store
        .archived_chat("arch-35")
        .ok_or("missing archive")?
        .clone();
    store.save_to(&store_dir, project)?;
    let transcripts = archive::transcript_directory(&store_dir, project);
    let hidden = transcripts.with_extension("hidden");
    fs::rename(&transcripts, &hidden)?;
    // Includes handles cloned before persistence. Their pending messages have been released.
    assert!(entry.load_from(&store_dir, project).is_err());
    let mut loaded = WorkspaceChatStore::load_from(&store_dir, project);
    assert!(loaded.load_error().is_none());
    assert_eq!(loaded.archived_chats().len(), 140);
    assert_eq!(loaded.chats, [] as [StoredChat; 0]);
    assert_eq!(loaded.next_chat_title(), "#140");
    let selected = loaded.archived_chat("arch-35").ok_or("missing selection")?;
    assert_eq!(selected.message_count, 1);
    assert!(selected.load_from(&store_dir, project).is_err());
    fs::create_dir(&transcripts)?;
    let selected_file = fs::read_dir(&hidden)?
        .filter_map(Result::ok)
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(&format!("{:016x}-", creso_core::hash::fnv1a(b"arch-35")))
        })
        .ok_or("missing selected transcript")?;
    fs::rename(
        selected_file.path(),
        transcripts.join(selected_file.file_name()),
    )?;
    let chat = selected.load_from(&store_dir, project)?;
    assert!(
        chat.messages
            .first()
            .is_some_and(|msg| msg.text.starts_with("Transcript 35:"))
    );
    assert_eq!(fs::read_dir(&transcripts)?.count(), 1);
    Ok(())
}

#[test]
fn split_migration_preserves_sources_on_failure_and_can_retry()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let project = directory.path();
    let store_dir = project.join("store");
    fs::create_dir(&store_dir)?;
    let legacy = store_dir.join(format!("{:016x}.archive.json", workspace_hash(project)));
    let archived = sample_chat("old-split", "Imported", project, true);
    let raw = serde_json::to_vec(&serde_json::json!({
        "chats": [&archived],
        "schema_version": SCHEMA_VERSION
    }))?;
    fs::write(&legacy, &raw)?;

    let transcript_directory = archive::transcript_directory(&store_dir, project);
    fs::write(&transcript_directory, b"blocked")?;
    let failed = WorkspaceChatStore::load_from(&store_dir, project);
    assert!(failed.load_error().is_some());
    assert!(failed.save_to(&store_dir, project).is_err());
    assert_eq!(fs::read(&legacy)?, raw);
    assert!(!WorkspaceChatStore::archive_path_for(&store_dir, project).exists());
    fs::remove_file(transcript_directory)?;

    let loaded = WorkspaceChatStore::load_from(&store_dir, project);
    assert!(loaded.load_error().is_none());
    let entry = loaded
        .archived_chat("old-split")
        .ok_or("missing migrated chat")?;
    assert_eq!(entry.load_from(&store_dir, project)?, archived);
    assert!(!legacy.exists());
    Ok(())
}

#[test]
fn moving_chats_recovers_at_both_sides_of_an_interrupted_save()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let project = directory.path();
    let store_dir = project.join("store");
    let mut store = WorkspaceChatStore::default();
    store.upsert(sample_chat("move", "Recover me", project, false));
    store.save_to(&store_dir, project)?;

    assert!(store.archive("move"));
    assert!(
        archive::persist(&store_dir, project, store.archived_chats(), || {
            Err(std::io::Error::other("active file write was interrupted").into())
        })
        .is_err()
    );
    let mut recovered = WorkspaceChatStore::load_from(&store_dir, project);
    assert_eq!(recovered.chats, [] as [StoredChat; 0]);
    let entry = recovered
        .archived_chat("move")
        .ok_or("missing recoverable archive")?
        .clone();
    let restored = entry.load_from(&store_dir, project)?;
    assert!(recovered.restore(&entry, restored));
    let archived_path = WorkspaceChatStore::archive_path_for(&store_dir, project);
    let interrupted_index = fs::read(&archived_path)?;
    recovered
        .take_persist_snapshot()
        .save_to(&store_dir, project)?;
    // Simulate interruption after writing the active file and before removing the archive entry.
    fs::write(&archived_path, interrupted_index)?;
    let mut recovered = WorkspaceChatStore::load_from(&store_dir, project);
    assert!(recovered.archived_chats().is_empty());
    assert_eq!(recovered.active_chats().len(), 1);
    assert!(recovered.has_pending_archive_write());
    recovered
        .take_persist_snapshot()
        .save_to(&store_dir, project)?;
    assert!(archive::read_index(&archived_path)?.is_some_and(|entries| entries.is_empty()));
    Ok(())
}

#[test]
fn coalescing_active_snapshot_preserves_unsaved_archive_payload() {
    let project = PathBuf::from("/tmp/creso-merge-archive");
    let mut store = WorkspaceChatStore::default();
    store.upsert(sample_chat("arch-1", "#1", &project, true));
    store.upsert(sample_chat("act-1", "#2", &project, false));

    let older_with_archive = store.take_persist_snapshot();
    assert!(older_with_archive.includes_archive());

    store.upsert(sample_chat("act-1", "#2 updated", &project, false));
    let mut newer_active_only = store.take_persist_snapshot();
    assert!(!newer_active_only.includes_archive());

    newer_active_only.preserve_unsaved_archive_from(older_with_archive);
    assert!(newer_active_only.includes_archive());
}

#[test]
fn schema_v1_round_trips_and_backs_up_unsupported_versions()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let store_dir = root.path().join("store");
    let project = root.path().join("proj");
    fs::create_dir_all(&project)?;

    let mut store = WorkspaceChatStore::default();
    assert_eq!(store.next_chat_title(), "#1");
    store.save_to(&store_dir, &project)?;

    let mut reloaded = WorkspaceChatStore::load_from(&store_dir, &project);
    assert_eq!(reloaded.schema_version, SCHEMA_VERSION);
    assert_eq!(reloaded.next_chat_title(), "#2");

    let path = WorkspaceChatStore::store_path_for(&store_dir, &project);
    let mut raw: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path)?)?;
    raw.as_object_mut()
        .ok_or("expected object")?
        .insert(String::from("schema_version"), serde_json::json!(9));
    fs::write(&path, serde_json::to_string_pretty(&raw)?)?;

    let recovered = WorkspaceChatStore::load_from(&store_dir, &project);
    assert_eq!(recovered, WorkspaceChatStore::default());
    let backups = fs::read_dir(&store_dir)?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("chat-recovery")
        })
        .count();
    assert_eq!(backups, 1);
    Ok(())
}

#[test]
fn rename_locks_title_and_rejects_blank_names() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let project = root.path().join("proj");
    fs::create_dir_all(&project)?;

    let mut store = WorkspaceChatStore::default();
    store.upsert(sample_chat("chat-1", "#1", &project, false));

    assert!(!store.rename("chat-1", "   "));
    assert!(!store.rename("missing", "Nope"));
    assert!(store.rename("chat-1", "  Fix parser  "));
    let renamed = store
        .chats
        .iter()
        .find(|chat| chat.id == "chat-1")
        .ok_or("missing chat")?;
    assert_eq!(renamed.title, "Fix parser");
    assert!(renamed.title_locked);

    let long = format!("  {}  ", "ä".repeat(MAX_CHAT_TITLE_CHARS + 40));
    assert!(store.rename("chat-1", &long));
    let truncated = store
        .chats
        .iter()
        .find(|chat| chat.id == "chat-1")
        .ok_or("missing chat")?;
    assert_eq!(truncated.title.chars().count(), MAX_CHAT_TITLE_CHARS);
    assert_eq!(truncated.title, "ä".repeat(MAX_CHAT_TITLE_CHARS));
    Ok(())
}

#[test]
fn delete_archived_removes_only_listed_archived_chats() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let store_dir = root.path().join("store");
    let project = root.path().join("proj");
    fs::create_dir_all(&project)?;

    let mut store = WorkspaceChatStore::load_from(&store_dir, &project);
    for id in ["a", "b", "c", "live"] {
        store.upsert(sample_chat(id, id, &project, false));
    }
    for id in ["a", "b", "c"] {
        assert!(store.archive(id));
    }

    assert_eq!(store.delete_archived(["a", "c", "live", "missing"]), 2);
    let left: Vec<&str> = store
        .archived_chats()
        .iter()
        .map(|chat| chat.id.as_str())
        .collect();
    assert_eq!(left, ["b"]);
    assert_eq!(store.active_chats().len(), 1);
    assert_eq!(store.delete_archived(std::iter::empty()), 0);

    store.save_to(&store_dir, &project)?;
    let reloaded = WorkspaceChatStore::load_from(&store_dir, &project);
    assert_eq!(reloaded.archived_chats().len(), 1);
    Ok(())
}

#[test]
fn chat_creation_order_reads_the_id_independently_of_the_provider() {
    assert_eq!(
        WorkspaceChatStore::chat_creation_order("codex-1700000000-10"),
        Some((1_700_000_000, 10))
    );
    assert_eq!(
        WorkspaceChatStore::chat_creation_order("antigravity-1700000001-2"),
        Some((1_700_000_001, 2))
    );
    assert_eq!(WorkspaceChatStore::chat_creation_order("legacy-chat"), None);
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

#[test]
fn queued_prompts_survive_a_reload_even_before_the_first_reply()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let store_dir = root.path().join("store");
    let project = root.path().join("proj");
    fs::create_dir_all(&project)?;

    let mut queue = crate::PromptQueue::default();
    queue.enqueue(String::from("Run the tests"), Vec::new());
    queue.enqueue(String::from("Then fix lint"), Vec::new());
    let mut planned = crate::ScheduledPromptQueue::default();
    planned.enqueue(
        String::from("Tomorrow morning"),
        Vec::new(),
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_001),
    );
    let queued = StoredChat {
        id: String::from("agy-queued"),
        messages: Vec::new(),
        queue: StoredPromptQueue {
            prompts: queue.iter().cloned().collect(),
            scheduled: planned.iter().cloned().collect(),
            resume: true,
        },
        ..sample_chat("unused", "Queued", &project, false)
    };
    let mut store = WorkspaceChatStore::load_from(&store_dir, &project);
    store.upsert(queued.clone());
    store.upsert(sample_chat("agy-plain", "Plain", &project, false));
    store.save_to(&store_dir, &project)?;

    let reloaded = WorkspaceChatStore::load_from(&store_dir, &project);
    let restored = reloaded
        .chats
        .iter()
        .find(|chat| chat.id == "agy-queued")
        .ok_or("queued chat dropped")?;
    assert_eq!(restored.queue, queued.queue);
    let plain = reloaded
        .chats
        .iter()
        .find(|chat| chat.id == "agy-plain")
        .ok_or("plain chat dropped")?;
    assert_eq!(plain.queue, StoredPromptQueue::default());
    Ok(())
}

/// Chats are data, so on Linux they live under `$XDG_DATA_HOME`, not in `~/.config`.
#[cfg(target_os = "linux")]
#[test]
fn linux_stores_chats_in_the_data_directory() {
    let store_dir = WorkspaceChatStore::default_store_dir();
    // Tests are a debug build, which never opens the chats of the installed app.
    assert!(store_dir.ends_with("cresoedit-dev/agent-chats") || !cfg!(debug_assertions));
    if let (Some(data), Some(config)) = (dirs::data_dir(), dirs::config_dir()) {
        assert!(store_dir.starts_with(&data));
        assert!(!store_dir.starts_with(&config));
    }
}

#[test]
fn the_open_time_survives_a_reload_and_defaults_to_zero() -> Result<(), Box<dyn std::error::Error>>
{
    let root = tempfile::tempdir()?;
    let store_dir = root.path().join("store");
    let project = root.path().join("proj");
    fs::create_dir_all(&project)?;
    let mut store = WorkspaceChatStore::load_from(&store_dir, &project);
    store.upsert(StoredChat {
        opened_at_ms: 1_700_000_000_123,
        delegation: crate::ChatDelegation::Off,
        ..sample_chat("agy-1", "Opened", &project, false)
    });
    store.save_to(&store_dir, &project)?;
    let reloaded = WorkspaceChatStore::load_from(&store_dir, &project);
    assert_eq!(
        reloaded
            .active_chats()
            .first()
            .map(|chat| chat.opened_at_ms),
        Some(1_700_000_000_123)
    );

    // Chats saved before the open time was recorded load with 0.
    let mut legacy = serde_json::to_value(sample_chat("agy-2", "Legacy", &project, false))?;
    if let Some(fields) = legacy.as_object_mut() {
        fields.remove("opened_at_ms");
    }
    let legacy: StoredChat = serde_json::from_value(legacy)?;
    assert_eq!(legacy.opened_at_ms, 0);
    Ok(())
}

#[test]
fn archived_chats_load_only_their_search_text() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let store_dir = root.path().join("store");
    let project = root.path().join("proj");
    fs::create_dir_all(&project)?;

    let mut store = WorkspaceChatStore::load_from(&store_dir, &project);
    store.upsert(sample_chat("agy-1", "Fix parser", &project, false));
    assert!(store.archive("agy-1"));
    let pending = store
        .archived_chat("agy-1")
        .ok_or("missing archive")?
        .clone();
    // Readable before the transcript is written.
    let expected = vec![SearchMessage {
        role: ChatMessageRole::User,
        text: String::from("Hello"),
    }];
    assert_eq!(
        pending.load_search_text_from(&store_dir, &project)?,
        expected
    );
    store.save_to(&store_dir, &project)?;

    let reloaded = WorkspaceChatStore::load_from(&store_dir, &project);
    let entry = reloaded.archived_chat("agy-1").ok_or("missing archive")?;
    assert_eq!(entry.load_search_text_from(&store_dir, &project)?, expected);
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

#[test]
fn a_chat_archived_while_a_subagent_worked_shows_it_as_stopped()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let mut chat = sample_chat("a", "chat", root.path(), false);
    let launch = crate::ToolCallInfo {
        call_id: String::from("launch"),
        subagent: Some(crate::SubagentInfo {
            state: Some(crate::SubagentState::Running),
            ..crate::SubagentInfo::default()
        }),
        ..crate::ToolCallInfo::default()
    };
    let message = chat.messages.first_mut().ok_or("no message")?;
    Arc::make_mut(message).tool_calls.push(launch);

    let mut store = WorkspaceChatStore::load_from(root.path(), root.path());
    store.upsert(chat);
    assert!(store.archive("a"));
    store.save_to(root.path(), root.path())?;
    let entry = store.archived_chat("a").ok_or("missing archive")?;
    let loaded = entry.load_from(root.path(), root.path())?;
    assert_eq!(crate::active_subagents(&loaded.messages).len(), 0);
    Ok(())
}
