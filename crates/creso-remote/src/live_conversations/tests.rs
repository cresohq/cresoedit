use super::{LiveConversation, LiveConversations, LiveLine, MOST_CONVERSATIONS};
use crate::live_call::LiveSpeaker;

fn conversation(id: &str, said: &str) -> LiveConversation {
    let line = |who, text: &str| LiveLine {
        who,
        text: text.to_owned(),
    };
    LiveConversation {
        lines: vec![
            line(LiveSpeaker::Host, "Hello"),
            line(LiveSpeaker::You, said),
        ],
        ..LiveConversation::new(id.to_owned())
    }
}

/// Its first line is gone, but it keeps its name.
fn saved_again(store: &LiveConversations, id: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut later = store.load(id).ok_or("gone")?;
    later.lines = conversation(id, "Yes").lines;
    Ok(store.save(&mut later)?)
}

#[cfg(unix)]
#[test]
fn other_users_cannot_read_them() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir()?;
    let store = LiveConversations::next_to(&dir.path().join("devices.json"));
    store.save(&mut conversation("a1", "Hi"))?;
    for (path, mode) in [
        (store.dir.clone(), 0o700),
        (store.dir.join("a1.json"), 0o600),
    ] {
        assert_eq!(std::fs::metadata(path)?.permissions().mode() & 0o777, mode);
    }
    Ok(())
}

#[test]
fn conversations_are_saved_listed_and_deleted() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let store = LiveConversations::next_to(&dir.path().join("devices.json"));
    assert!(store.list().conversations.is_empty());
    let mut saved = conversation("a1", &"x".repeat(90));
    store.save(&mut saved)?;
    assert_eq!(store.load("a1"), Some(saved));
    std::fs::write(store.dir.join("b2.json"), "{")?;
    std::fs::write(store.dir.join("notes.txt"), "mine")?;
    let list = store.list().conversations;
    let titles: Vec<&str> = list.iter().map(|one| one.title.as_str()).collect();
    assert_eq!(titles, [format!("{}…", "x".repeat(80))]);
    saved_again(&store, "a1")?;
    assert_eq!(
        store
            .list()
            .conversations
            .first()
            .map(|one| one.title.len()),
        Some(83)
    );
    store.delete("a1")?;
    store.delete("a1")?;
    assert!(!store.contains("a1"));
    Ok(())
}

#[test]
fn an_id_never_leaves_the_folder() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let devices = dir.path().join("devices.json");
    std::fs::write(&devices, "{}")?;
    let store = LiveConversations::next_to(&devices);
    store.save(&mut conversation("a1", "Hi"))?;
    for id in ["../devices", "", "a/b", "..", &"a".repeat(65)] {
        assert_eq!(store.load(id), None, "{id}");
        store.delete(id)?;
        assert!(store.save(&mut conversation(id, "Hi")).is_err(), "{id}");
    }
    assert!(devices.exists());
    Ok(())
}

#[test]
fn the_oldest_make_room() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let store = LiveConversations::next_to(&dir.path().join("devices.json"));
    std::fs::create_dir_all(&store.dir)?;
    for number in 0..MOST_CONVERSATIONS {
        let mut old = conversation(&format!("old{number}"), "Hi");
        old.title = String::from("Hi");
        old.updated_at_secs = u64::try_from(number)?;
        let text = serde_json::to_vec(&old)?;
        std::fs::write(store.dir.join(format!("old{number}.json")), text)?;
    }
    store.save(&mut conversation("new", "Hi"))?;
    assert_eq!(store.list().conversations.len(), MOST_CONVERSATIONS);
    assert!(!store.contains("old0"));
    assert!(store.contains("old1") && store.contains("new"));
    Ok(())
}
