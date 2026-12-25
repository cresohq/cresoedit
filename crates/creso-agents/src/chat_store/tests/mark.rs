use super::*;

#[test]
fn a_chat_saved_without_the_field_is_unmarked() -> Result<(), serde_json::Error> {
    let chat = sample_chat("a", "chat", Path::new("/local"), false);
    let json = serde_json::to_string(&chat)?;
    assert!(!json.contains("marked"));
    assert!(!serde_json::from_str::<StoredChat>(&json)?.marked);
    Ok(())
}

#[test]
fn marking_keeps_the_order_and_survives_reload_archive_and_restore()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let store_dir = root.path().join("store");
    let project = root.path().join("proj");
    fs::create_dir_all(&project)?;

    let mut store = WorkspaceChatStore::default();
    store.upsert(sample_chat("old", "Old", &project, false));
    store.upsert(sample_chat("new", "New", &project, false));
    for (chat, secs) in store.chats.iter_mut().zip([20, 10]) {
        chat.updated_at_secs = secs;
    }
    let order = |store: &WorkspaceChatStore| -> Vec<(String, u64)> {
        let chats = store.chats.iter();
        chats.map(|c| (c.id.clone(), c.updated_at_secs)).collect()
    };
    let before = order(&store);
    let last = before.last().ok_or("missing chat")?.0.clone();
    assert!(store.set_marked(&last, true));
    assert!(!store.set_marked("missing", true));
    assert_eq!(order(&store), before);

    store.save_to(&store_dir, &project)?;
    let mut store = WorkspaceChatStore::load_from(&store_dir, &project);
    let marked = |store: &WorkspaceChatStore| store.chats.iter().any(|c| c.id == last && c.marked);
    assert!(marked(&store));

    assert!(store.archive(&last));
    store.save_to(&store_dir, &project)?;
    let mut store = WorkspaceChatStore::load_from(&store_dir, &project);
    let entry = store.archived_chat(&last).ok_or("not archived")?.clone();
    let chat = entry.load_from(&store_dir, &project)?;
    assert!(store.restore(&entry, chat));
    assert!(marked(&store));
    Ok(())
}
