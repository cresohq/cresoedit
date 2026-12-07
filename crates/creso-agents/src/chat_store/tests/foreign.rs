//! Chats of providers this build does not know survive loading and saving.

use serde_json::{Value, json};

use super::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn set(object: &mut Value, key: &str, value: Value) -> Result<(), &'static str> {
    object
        .as_object_mut()
        .ok_or("not an object")?
        .insert(key.to_owned(), value);
    Ok(())
}

fn chats(file: &Value) -> Result<&Vec<Value>, &'static str> {
    file.get("chats")
        .and_then(Value::as_array)
        .ok_or("chats missing")
}

/// Turns a stored chat into one a newer build wrote for a provider unknown here.
fn foreign_chat(id: &str, cwd: &Path) -> Result<Value, Box<dyn std::error::Error>> {
    let mut chat = serde_json::to_value(sample_chat(id, "Future chat", cwd, false))?;
    set(&mut chat, "provider", json!("future"))?;
    set(&mut chat, "field_from_the_future", json!({ "kept": true }))?;
    Ok(chat)
}

fn read_json(path: &Path) -> Result<Value, Box<dyn std::error::Error>> {
    Ok(serde_json::from_str(&fs::read_to_string(path)?)?)
}

#[test]
fn active_chats_of_unknown_providers_are_kept_on_disk() -> TestResult {
    let root = tempfile::tempdir()?;
    let store_dir = root.path().join("store");
    let project = root.path().join("project");
    fs::create_dir_all(&store_dir)?;
    fs::create_dir_all(&project)?;
    let known = serde_json::to_value(sample_chat("agy-1", "Known", &project, false))?;
    let foreign = foreign_chat("future-1", &project)?;
    let active_path = WorkspaceChatStore::store_path_for(&store_dir, &project);
    fs::write(
        &active_path,
        serde_json::to_string(&json!({
            "schema_version": SCHEMA_VERSION,
            "chats": [known, foreign],
            "last_chat_number": 2,
        }))?,
    )?;

    let mut store = WorkspaceChatStore::load_from(&store_dir, &project);
    assert_eq!(store.load_error(), None);
    let ids: Vec<_> = store.active_chats().iter().map(|c| c.id.clone()).collect();
    assert_eq!(ids, ["agy-1"]);

    store.upsert(sample_chat("agy-2", "Another", &project, false));
    store
        .take_persist_snapshot()
        .save_to(&store_dir, &project)?;
    let saved = read_json(&active_path)?;
    let saved_chats = chats(&saved)?;
    assert_eq!(saved_chats.iter().filter(|c| **c == foreign).count(), 1);
    assert_eq!(saved_chats.len(), 3);

    // Saving twice keeps a single copy.
    let mut reloaded = WorkspaceChatStore::load_from(&store_dir, &project);
    assert_eq!(reloaded.active_chats().len(), 2);
    reloaded
        .take_persist_snapshot()
        .save_to(&store_dir, &project)?;
    let saved = read_json(&active_path)?;
    let saved_chats = chats(&saved)?;
    assert_eq!(saved_chats.iter().filter(|c| **c == foreign).count(), 1);
    Ok(())
}

#[test]
fn archived_chats_of_unknown_providers_keep_their_index_entry_and_transcript() -> TestResult {
    let root = tempfile::tempdir()?;
    let store_dir = root.path().join("store");
    let project = root.path().join("project");
    fs::create_dir_all(&project)?;
    let mut store = WorkspaceChatStore::load_from(&store_dir, &project);
    store.upsert(sample_chat("agy-1", "Known", &project, false));
    assert!(store.archive("agy-1"));
    store.save_to(&store_dir, &project)?;

    // Add an entry a newer build wrote for an unknown provider, with its transcript.
    let index_path = WorkspaceChatStore::archive_path_for(&store_dir, &project);
    let mut index = read_json(&index_path)?;
    let mut entry = chats(&index)?.first().ok_or("entry missing")?.clone();
    set(&mut entry, "id", json!("future-1"))?;
    set(&mut entry, "provider", json!("future"))?;
    let transcript_id = json!({ "chat_hash": 1, "timestamp": 2, "process": 3, "sequence": 4 });
    set(&mut entry, "transcript", transcript_id)?;
    let mut entries = chats(&index)?.clone();
    entries.push(entry.clone());
    set(&mut index, "chats", Value::Array(entries))?;
    fs::write(&index_path, serde_json::to_string(&index)?)?;
    let transcript = archive::transcript_directory(&store_dir, &project)
        .join("0000000000000001-0000000000000002-00000003-0000000000000004.json");
    fs::write(
        &transcript,
        serde_json::to_string(&foreign_chat("future-1", &project)?)?,
    )?;

    let mut store = WorkspaceChatStore::load_from(&store_dir, &project);
    assert_eq!(store.load_error(), None);
    let ids: Vec<_> = store
        .archived_chats()
        .iter()
        .map(|c| c.id.clone())
        .collect();
    assert_eq!(ids, ["agy-1"]);

    // Removing the known chat rewrites the index and deletes unused transcripts.
    assert!(store.delete_permanently("agy-1"));
    store
        .take_persist_snapshot()
        .save_to(&store_dir, &project)?;
    let saved = read_json(&index_path)?;
    assert_eq!(saved.get("chats"), Some(&json!([entry])));
    assert!(transcript.exists());

    // Archiving another chat keeps it too.
    let mut store = WorkspaceChatStore::load_from(&store_dir, &project);
    store.upsert(sample_chat("agy-2", "Second", &project, false));
    assert!(store.archive("agy-2"));
    store
        .take_persist_snapshot()
        .save_to(&store_dir, &project)?;
    let saved = read_json(&index_path)?;
    let saved_chats = chats(&saved)?;
    assert_eq!(saved_chats.len(), 2);
    assert!(saved_chats.contains(&entry));
    assert!(transcript.exists());
    Ok(())
}

#[test]
fn broken_chats_of_known_providers_still_fail_to_parse() -> TestResult {
    let root = tempfile::tempdir()?;
    let store_dir = root.path().join("store");
    let project = root.path().join("project");
    fs::create_dir_all(&store_dir)?;
    let mut broken = serde_json::to_value(sample_chat("agy-1", "Known", &project, false))?;
    set(&mut broken, "messages", json!("not a list"))?;
    let active_path = WorkspaceChatStore::store_path_for(&store_dir, &project);
    fs::write(
        &active_path,
        serde_json::to_string(&json!({
            "schema_version": SCHEMA_VERSION,
            "chats": [broken],
            "last_chat_number": 1,
        }))?,
    )?;
    let store = WorkspaceChatStore::load_from(&store_dir, &project);
    assert_eq!(store.active_chats().len(), 0);
    let recovery = fs::read_dir(&store_dir)?
        .filter_map(Result::ok)
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("chat-recovery")
        });
    assert!(recovery);
    Ok(())
}
