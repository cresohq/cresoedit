use super::*;
use crate::ChatMessageRole;

fn sample_chat(id: &str, title: &str, cwd: &Path, archived: bool) -> StoredChat {
    StoredChat {
        id: id.to_owned(),
        provider: ProviderId::Antigravity,
        profile_id: None,
        profile_label: String::from("Default"),
        account_label: None,
        remote_session_id: Some(String::from("remote-1")),
        model_id: Some(String::from("gemini-3-pro")),
        title: title.to_owned(),
        title_locked: false,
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
        })],
        usage: UsageSnapshot::default(),
        archived,
        needs_history_handoff: false,
        updated_at_secs: 0,
    }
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
    let restored = reloaded_a.unarchive("agy-1");
    assert!(restored.is_some());
    assert_eq!(restored.as_ref().map(|c| c.messages.len()), Some(1));
    assert_eq!(
        restored.as_ref().and_then(|c| c.model_id.as_deref()),
        Some("gemini-3-pro")
    );
    assert_eq!(reloaded_a.archived_chats().len(), 0);

    assert!(reloaded_a.archive("agy-1"));
    assert!(reloaded_a.delete_permanently("agy-1"));
    assert_eq!(reloaded_a.chats.len(), 0);
    reloaded_a.save_to(&store_dir, &project_a)?;
    // Deleting the last archived chat removes the archive file cleanly.
    assert!(!WorkspaceChatStore::archive_path_for(&store_dir, &project_a).exists());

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
        archive_dirty: false,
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
    assert!(snap.includes_archive());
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
