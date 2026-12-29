//! Saving, loading, and what happens to damaged files, newer versions, and failed writes.

use std::io::Write as _;

use serde_json::{Value, json};

use super::*;
use crate::{QueuedPrompt, ScheduledPrompt};

fn chat_path(dir: &Path, id: &str) -> PathBuf {
    dir.join("projects")
        .join(project_key(project()))
        .join(chat_file_name(id))
}

/// Changes the saved JSON of a chat: its first line and its messages.
fn rewrite(path: &Path, change: impl FnOnce(&mut Value, &mut Value)) -> TestResult {
    let text = fs::read_to_string(path)?;
    let (header, body) = text.split_once('\n').ok_or("no first line")?;
    let (mut header, mut body) = (serde_json::from_str(header)?, serde_json::from_str(body)?);
    change(&mut header, &mut body);
    fs::write(path, format!("{header}\n{body}"))?;
    Ok(())
}

/// Sets a field of the object at `place`.
fn put(json: &mut Value, place: &str, key: &str, value: Value) {
    let object = json.pointer_mut(place).and_then(Value::as_object_mut);
    assert!(object.is_some(), "there is no object at {place:?}");
    if let Some(object) = object {
        object.insert(key.to_owned(), value);
    }
}

#[test]
fn a_chat_comes_back_as_it_was_saved() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut saved = chat("a", &["Hello", "World"]);
    saved.queue = StoredPromptQueue {
        prompts: vec![QueuedPrompt {
            id: 1,
            text: String::from("next"),
            attachments: Vec::new(),
        }],
        scheduled: vec![ScheduledPrompt {
            id: 1,
            text: String::from("tomorrow"),
            attachments: Vec::new(),
            send_at: SystemTime::UNIX_EPOCH + Duration::from_secs(4_000_000_000),
        }],
        resume: true,
    };
    let mut files = ChatFiles::open(dir.path())?;
    files.save(project(), &saved)?;
    drop(files);

    let mut files = ChatFiles::open(dir.path())?;
    let loaded = files.load(project(), "a")?;
    assert_eq!(loaded.chat, saved);
    assert!(!loaded.queue_paused);
    let list = files.list(project())?;
    let summary = list.chats.first().ok_or("not listed")?;
    assert_eq!(
        (summary.message_count, summary.queued, summary.scheduled),
        (2, 1, 1)
    );
    assert_eq!(
        files.list(Path::new("/work/other"))?,
        ProjectChats::default()
    );
    assert_eq!(files.take_problems(), []);
    Ok(())
}

#[test]
fn only_one_program_writes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let first = ChatFiles::open(dir.path())?;
    let second = ChatFiles::open(dir.path());
    assert!(matches!(second, Err(ChatFilesError::InUse(_))));
    drop(first);
    ChatFiles::open(dir.path())?;
    Ok(())
}

#[test]
fn a_folder_of_a_newer_version_is_not_touched() -> TestResult {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join(MARKER), br#"{"format":2,"new":true}"#)?;
    fs::create_dir(dir.path().join("tmp"))?;
    fs::write(dir.path().join("tmp/left"), b"x")?;
    let before = contents(dir.path())?;
    let error = ChatFiles::open(dir.path()).err().ok_or("opened")?;
    assert!(matches!(error, ChatFilesError::UpdateNeeded { found: 2 }));
    assert!(error.to_string().contains("update"), "{error}");
    assert_eq!(contents(dir.path())?, before);
    Ok(())
}

#[test]
fn a_chat_of_a_newer_version_is_not_touched() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut files = ChatFiles::open(dir.path())?;
    files.save(project(), &chat("a", &["Hello"]))?;
    files.save(project(), &chat("b", &["Hello"]))?;
    let path = chat_path(dir.path(), "a");
    fs::write(&path, b"{\"format\":2,\"chat\":[]}\nanything")?;
    let before = fs::read(&path)?;

    let results = [
        files.save(project(), &chat("a", &["Changed"])),
        files.load(project(), "a").map(drop),
        files.rename(project(), "a", "Title"),
        files.delete(project(), "a").map(drop),
    ];
    for result in results {
        assert!(matches!(
            result,
            Err(ChatFilesError::UpdateNeeded { found: 2 })
        ));
    }
    assert_eq!(ids(&mut files)?, ["b"]);
    let problems = files.take_problems();
    assert!(
        matches!(problems.as_slice(), [problem] if problem.kind == ProblemKind::Newer),
        "{problems:?}"
    );
    assert_eq!(fs::read(&path)?, before);
    Ok(())
}

fn cut(bytes: &[u8]) -> &[u8] {
    bytes.get(..bytes.len() - 5).unwrap_or_default()
}

type Damage = fn(&[u8]) -> Vec<u8>;

/// Breaks chat `a` in several ways and checks that it is kept and that chat `b` does not notice.
#[test]
fn a_damaged_chat_is_set_aside_with_its_content() -> TestResult {
    let whole = |path: &Path| fs::read(path);
    let cases: [(&str, Damage, bool); 4] = [
        ("empty", |_| Vec::new(), true),
        ("zeros", |old| vec![0; old.len()], true),
        ("cut off", |old| cut(old).to_vec(), false),
        ("not text", |old| [cut(old), b"\xff\"}]}"].concat(), false),
    ];
    for (name, damage, seen_in_list) in cases {
        let dir = tempfile::tempdir()?;
        let mut files = ChatFiles::open(dir.path())?;
        files.save(project(), &chat("a", &["Hello"]))?;
        files.save(project(), &chat("b", &["Hello"]))?;
        let path = chat_path(dir.path(), "a");
        let damaged = damage(&whole(&path)?);
        fs::write(&path, &damaged)?;

        // The list reads no messages, so it only notices a damaged first line.
        let listed = ids(&mut files)?;
        assert_eq!(listed.len(), if seen_in_list { 1 } else { 2 }, "{name}");
        if !seen_in_list {
            let error = files.load(project(), "a").err().ok_or("loaded")?;
            assert!(
                matches!(error, ChatFilesError::Damaged(_)),
                "{name}: {error}"
            );
        }
        let problems = files.take_problems();
        let [problem] = problems.as_slice() else {
            return Err(format!("{name}: {problems:?}").into());
        };
        let ProblemKind::SetAside(kept) = &problem.kind else {
            return Err(format!("{name}: {problem:?}").into());
        };
        assert_eq!(whole(kept)?, damaged, "{name}");
        assert!(!path.exists(), "{name}");
        let missing = files.load(project(), "a");
        assert!(matches!(missing, Err(ChatFilesError::Missing(_))), "{name}");
        assert_eq!(
            texts(&files.load(project(), "b")?.chat),
            ["Hello"],
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn saving_over_a_damaged_chat_keeps_the_damaged_content() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = chat_path(dir.path(), "a");
    for damaged in [
        &b"garbage"[..],
        b"{\"format\":1,\"id\":\"a\"}\n{\"messages\":7}",
    ] {
        // A program that has not saved this chat yet reads it first.
        let mut files = ChatFiles::open(dir.path())?;
        files.save(project(), &chat("a", &["Hello"]))?;
        drop(files);
        fs::write(&path, damaged)?;
        let mut files = ChatFiles::open(dir.path())?;
        files.save(project(), &chat("a", &["New"]))?;
        assert_eq!(texts(&files.load(project(), "a")?.chat), ["New"]);
        let problems = files.take_problems();
        let Some(ProblemKind::SetAside(kept)) = problems.first().map(|p| &p.kind) else {
            return Err(format!("{problems:?}").into());
        };
        assert_eq!(fs::read(kept)?, damaged);
    }
    Ok(())
}

#[test]
fn a_damaged_marker_does_not_hide_the_chats() -> TestResult {
    let dir = tempfile::tempdir()?;
    ChatFiles::open(dir.path())?.save(project(), &chat("a", &["Hello"]))?;
    fs::write(dir.path().join(MARKER), b"")?;
    let mut files = ChatFiles::open(dir.path())?;
    assert_eq!(files.take_problems().len(), 1);
    assert_eq!(ids(&mut files)?, ["a"]);
    drop(files);
    assert_eq!(ChatFiles::open(dir.path())?.take_problems(), []);
    Ok(())
}

#[test]
fn a_failed_write_leaves_the_old_version() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut files = ChatFiles::open(dir.path())?;
    files.save(project(), &chat("a", &["Hello"]))?;
    let before = contents(dir.path())?;
    let path = chat_path(dir.path(), "a");
    let result = files.write(&path, |file| {
        file.write_all(b"half")?;
        Err(std::io::ErrorKind::StorageFull.into())
    });
    let Err(ChatFilesError::Io {
        path: named,
        source,
    }) = result
    else {
        return Err("a full disk was not reported".into());
    };
    assert_eq!(
        (named, source.kind()),
        (path, std::io::ErrorKind::StorageFull)
    );
    assert_eq!(contents(dir.path())?, before);

    // Saving itself reports it as well: nothing can be created in `tmp`.
    fs::remove_dir(dir.path().join("tmp"))?;
    assert!(matches!(
        files.save(project(), &chat("a", &["Changed"])),
        Err(ChatFilesError::Io { .. })
    ));
    assert_eq!(contents(dir.path())?, before);
    Ok(())
}

/// A folder that cannot be written to: chats can still be read, and nothing is lost.
#[cfg(unix)]
#[test]
fn missing_permission_is_reported_and_changes_nothing() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir()?;
    let mut files = ChatFiles::open(dir.path())?;
    files.save(project(), &chat("a", &["Hello"]))?;
    files.save(project(), &chat("b", &["Hello"]))?;
    fs::write(chat_path(dir.path(), "b"), b"garbage")?;
    let before = contents(dir.path())?;
    let folder = files.project_dir(project());
    let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode));
    allow(0o500)?;
    if fs::write(folder.join("probe"), b"").is_ok() {
        // The administrator may write everywhere.
        return Ok(());
    }
    let results = [
        files.save(project(), &chat("a", &["Changed"])),
        files.save(project(), &chat("b", &["Changed"])),
        files.save(project(), &chat("c", &["New"])),
        files.delete(project(), "a").map(drop),
    ];
    let listed = ids(&mut files)?;
    let problems = files.take_problems();
    allow(0o700)?;
    for result in results {
        assert!(
            matches!(result, Err(ChatFilesError::Io { .. })),
            "{result:?}"
        );
    }
    assert_eq!(listed, ["a"]);
    assert!(
        matches!(problems.as_slice(), [problem] if problem.kind == ProblemKind::Unreadable),
        "{problems:?}"
    );
    assert_eq!(contents(dir.path())?, before);
    Ok(())
}

#[test]
fn a_message_being_sent_is_known_after_a_crash() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut files = ChatFiles::open(dir.path())?;
    let mut sending = chat("a", &["First", "Second"]);
    files.save_before_sending(project(), &sending, 2)?;
    drop(files);

    // The program ended before the agent answered.
    let mut files = ChatFiles::open(dir.path())?;
    assert_eq!(files.load(project(), "a")?.being_sent, [2]);
    let list = files.list(project())?;
    assert_eq!(list.chats.first().map(|c| &*c.being_sent), Some(&[2][..]));
    // Other changes do not clear the note.
    sending.marked = true;
    files.save(project(), &sending)?;
    files.rename(project(), "a", "Named")?;
    assert_eq!(files.load(project(), "a")?.being_sent, [2]);
    files.save_sent(project(), &sending, 2)?;
    assert_eq!(files.load(project(), "a")?.being_sent, [] as [u64; 0]);

    // Going back in the chat removes the message, and the note with it.
    files.save_before_sending(project(), &sending, 2)?;
    sending.messages.truncate(1);
    files.save(project(), &sending)?;
    assert_eq!(files.load(project(), "a")?.being_sent, [] as [u64; 0]);
    assert!(matches!(
        files.save_before_sending(project(), &sending, 2),
        Err(ChatFilesError::MissingMessage { message_id: 2, .. })
    ));
    Ok(())
}

#[test]
fn fields_of_newer_versions_survive_saving() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut changed = chat("a", &["First", "Second"]);
    ChatFiles::open(dir.path())?.save(project(), &changed)?;
    let path = chat_path(dir.path(), "a");
    rewrite(&path, |header, body| {
        put(header, "", "new", json!({"x": 1}));
        put(header, "/chat", "new", json!([1, 2]));
        put(body, "", "new", json!("body"));
        put(body, "/messages/1", "new", json!(true));
        put(body, "/messages/1", "provider", json!("future"));
    })?;

    let mut files = ChatFiles::open(dir.path())?;
    let loaded = files.load(project(), "a")?.chat;
    assert_eq!(loaded, changed);
    // The first message goes, the second changes, a third comes. Saved twice, as the store
    // remembers which chats have nothing to keep.
    changed.messages.remove(0);
    if let Some(message) = changed.messages.first_mut() {
        Arc::make_mut(message).thinking = String::from("Hm");
    }
    changed
        .messages
        .push(message(3, ChatMessageRole::User, "Third"));
    for _ in 0..2 {
        files.save(project(), &changed)?;
        files.set_marked(project(), "a", true)?;
    }
    changed.marked = true;
    assert_eq!(files.load(project(), "a")?.chat, changed);
    rewrite(&path, |header, body| {
        assert_eq!(header.pointer("/new"), Some(&json!({"x": 1})));
        assert_eq!(header.pointer("/chat/new"), Some(&json!([1, 2])));
        assert_eq!(body.pointer("/new"), Some(&json!("body")));
        assert_eq!(body.pointer("/messages/0/thinking"), Some(&json!("Hm")));
        assert_eq!(body.pointer("/messages/0/new"), Some(&json!(true)));
        assert_eq!(body.pointer("/messages/0/provider"), Some(&json!("future")));
        assert_eq!(body.pointer("/messages/1/new"), None);
    })
}

#[test]
fn a_chat_of_an_unknown_provider_is_kept_and_named() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut files = ChatFiles::open(dir.path())?;
    files.save(project(), &chat("a", &["Hello"]))?;
    drop(files);
    let path = chat_path(dir.path(), "a");
    rewrite(&path, |header, body| {
        put(header, "/chat", "provider", json!("future"));
        put(body, "", "messages", json!({"shape": "new"}));
    })?;
    let before = fs::read(&path)?;

    let mut files = ChatFiles::open(dir.path())?;
    let list = files.list(project())?;
    assert_eq!(list.chats, []);
    let unknown = UnknownProviderChat {
        id: String::from("a"),
        provider: String::from("future"),
    };
    assert_eq!(list.unknown_provider, [unknown]);
    for result in [
        files.load(project(), "a").map(drop),
        files.save(project(), &chat("a", &["Other"])),
    ] {
        assert!(matches!(
            result,
            Err(ChatFilesError::UnknownProvider { .. })
        ));
    }
    assert_eq!(fs::read(&path)?, before);
    assert_eq!(files.take_problems(), []);
    assert!(files.delete(project(), "a")?);
    Ok(())
}

#[test]
fn titles_marks_and_the_archive_change_without_the_messages() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut files = ChatFiles::open(dir.path())?;
    files.save(project(), &chat("a", &["Hello"]))?;
    files.save(project(), &chat("b", &["Hello"]))?;
    files.set_marked(project(), "b", true)?;
    assert_eq!(ids(&mut files)?, ["a", "b"], "a mark does not move a chat");
    files.rename(project(), "b", "  Mine ")?;
    files.set_archived(project(), "b", true)?;
    assert_eq!(ids(&mut files)?, ["b", "a"]);
    let loaded = files.load(project(), "b")?.chat;
    assert_eq!(loaded.title, "Mine");
    assert!(loaded.title_locked && loaded.archived && loaded.marked);
    assert_eq!(texts(&loaded), ["Hello"]);
    assert!(matches!(
        files.rename(project(), "c", "x"),
        Err(ChatFilesError::Missing(_))
    ));
    Ok(())
}

#[test]
fn a_deleted_chat_and_its_number_do_not_come_back() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut files = ChatFiles::open(dir.path())?;
    assert_eq!(files.next_chat_title(project())?, "#1");
    let mut numbered = chat("a", &["Hello"]);
    numbered.title = String::from("#7");
    files.save(project(), &numbered)?;
    assert_eq!(files.next_chat_title(project())?, "#8");
    assert!(files.delete(project(), "a")?);
    assert!(!files.delete(project(), "a")?);
    // A turn that still ran saves once more.
    let late = files.save(project(), &numbered);
    assert!(matches!(late, Err(ChatFilesError::Missing(_))));
    drop(files);
    let mut files = ChatFiles::open(dir.path())?;
    assert_eq!(ids(&mut files)?, [] as [&str; 0]);
    assert_eq!(files.next_chat_title(project())?, "#9");
    Ok(())
}

#[test]
fn saving_a_chat_writes_no_other_file() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut files = ChatFiles::open(dir.path())?;
    for id in ["a", "b", "c"] {
        files.save(project(), &chat(id, &["Hello"]))?;
    }
    age(dir.path())?;
    let modified = |id: &str| fs::metadata(chat_path(dir.path(), id))?.modified();
    let before = (modified("a")?, modified("b")?, modified("c")?);
    files.save(project(), &chat("b", &["Hello", "More"]))?;
    assert_eq!((modified("a")?, modified("c")?), (before.0, before.2));
    assert!(modified("b")? > before.1);
    Ok(())
}

#[test]
fn an_archived_chat_is_read_without_the_store() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut files = ChatFiles::open(dir.path())?;
    files.save(project(), &chat("a", &["Hello", "World"]))?;
    let entry = |files: &mut ChatFiles| -> TestResult<ArchivedChat> {
        let chat = files.list(project())?.chats.pop().ok_or("no chat")?;
        Ok(ArchivedChat::from(chat))
    };
    let active = entry(&mut files)?;
    assert!(matches!(active.load(), Err(ChatFilesError::Missing(_))));

    files.set_archived(project(), "a", true)?;
    // The store is open in this program meanwhile.
    let archived = entry(&mut files)?;
    assert_eq!(texts(&archived.load()?.chat), ["Hello", "World"]);
    let found = archived.load_search_text()?;
    let found: Vec<_> = found.iter().map(|found| found.text.as_str()).collect();
    assert_eq!(found, ["Hello", "World"]);

    let path = chat_path(dir.path(), "a");
    let bytes = fs::read(&path)?;
    fs::write(&path, cut(&bytes))?;
    assert!(matches!(archived.load(), Err(ChatFilesError::Damaged(_))));
    assert_eq!(fs::read(&path)?, cut(&bytes), "reading changes nothing");
    files.delete(project(), "a")?;
    assert!(matches!(archived.load(), Err(ChatFilesError::Missing(_))));
    Ok(())
}

#[test]
fn a_program_that_counts_by_itself_goes_on_after_the_last_number() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut files = ChatFiles::open(dir.path())?;
    let mut numbered = chat("a", &["Hello"]);
    numbered.title = String::from("#3");
    files.save(project(), &numbered)?;
    assert_eq!(files.last_chat_number(project())?, 3);
    files.note_chat_number(project(), 5)?;
    files.note_chat_number(project(), 4)?;
    drop(files);
    let mut files = ChatFiles::open(dir.path())?;
    assert_eq!(files.last_chat_number(project())?, 5);
    Ok(())
}
