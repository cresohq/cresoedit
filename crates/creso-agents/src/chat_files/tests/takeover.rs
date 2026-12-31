//! Taking over from the old folder while an older editor may go on using it. Today's store plays
//! the older editor.

use super::*;
use crate::{QueuedPrompt, ScheduledPrompt, WorkspaceChatStore};

struct Folders {
    _root: tempfile::TempDir,
    old: PathBuf,
    new: PathBuf,
}

impl Folders {
    fn new() -> TestResult<Self> {
        let root = tempfile::tempdir()?;
        Ok(Self {
            old: root.path().join("agent-chats"),
            new: root.path().join("chats"),
            _root: root,
        })
    }

    /// Lets an older editor change its chats.
    fn older_editor(
        &self,
        change: impl FnOnce(&mut WorkspaceChatStore) -> TestResult,
    ) -> TestResult {
        let mut store = WorkspaceChatStore::load_from(&self.old, project());
        change(&mut store)?;
        store.save_to(&self.old, project())?;
        Ok(())
    }

    /// Lets an older editor save `chats`.
    fn older_editor_saves(&self, chats: &[StoredChat]) -> TestResult {
        self.older_editor(|store| {
            for chat in chats {
                store.upsert(chat.clone());
            }
            Ok(())
        })
    }

    /// Takes over and checks that the old folder is the same afterwards, to the byte.
    fn take_over(&self) -> TestResult<(ChatFiles, Takeover)> {
        let before = contents(&self.old)?;
        let mut files = ChatFiles::open(&self.new)?;
        let result = files.take_over(&self.old, project())?;
        assert_eq!(contents(&self.old)?, before, "the old folder changed");
        Ok((files, result))
    }
}

fn names(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

fn queued(text: &str) -> StoredPromptQueue {
    StoredPromptQueue {
        prompts: vec![QueuedPrompt {
            id: 1,
            text: text.to_owned(),
            attachments: Vec::new(),
        }],
        scheduled: vec![ScheduledPrompt {
            id: 1,
            text: text.to_owned(),
            attachments: Vec::new(),
            send_at: SystemTime::UNIX_EPOCH,
        }],
        resume: true,
    }
}

#[test]
fn new_and_continued_chats_are_fetched_again() -> TestResult {
    let folders = Folders::new()?;
    folders.older_editor_saves(&[chat("a", &["1"]), chat("b", &["1"])])?;
    let (files, first) = folders.take_over()?;
    assert_eq!(first.added.len(), 2);
    drop(files);

    folders.older_editor_saves(&[chat("a", &["1", "2"]), chat("c", &["1"])])?;
    let (mut files, second) = folders.take_over()?;
    assert_eq!(second.added, names(&["c"]));
    assert_eq!(second.updated, names(&["a"]));
    assert_eq!(second.copies, names(&[]));
    assert_eq!(texts(&files.load(project(), "a")?.chat), ["1", "2"]);
    assert_eq!(files.take_problems(), []);
    Ok(())
}

#[test]
fn unchanged_old_files_are_not_read_again() -> TestResult {
    let folders = Folders::new()?;
    folders.older_editor_saves(&[chat("a", &["1"])])?;
    let ledger = |folders: &Folders| {
        let dir = folders.new.join("projects").join(project_key(project()));
        dir.join(super::super::takeover::LEDGER)
    };
    // Written a moment ago: another write could still get the same time.
    drop(folders.take_over()?);
    assert!(!ledger(&folders).exists());
    age(&folders.old)?;
    drop(folders.take_over()?);
    assert!(ledger(&folders).exists());

    // Same size and time, so only somebody who reads the file sees the difference.
    let path = WorkspaceChatStore::store_path_for(&folders.old, project());
    let modified = fs::metadata(&path)?.modified()?;
    let text = fs::read_to_string(&path)?.replace("\"id\":\"a\"", "\"id\":\"b\"");
    fs::write(&path, text)?;
    fs::File::options()
        .write(true)
        .open(&path)?
        .set_modified(modified)?;
    let (mut files, result) = folders.take_over()?;
    assert_eq!(result, Takeover::default());
    assert_eq!(ids(&mut files)?, ["a"]);
    Ok(())
}

#[test]
fn a_chat_that_went_on_in_both_places_is_kept_twice() -> TestResult {
    let folders = Folders::new()?;
    folders.older_editor_saves(&[chat("a", &["1"])])?;
    let (mut files, _) = folders.take_over()?;
    files.save(project(), &chat("a", &["1", "here"]))?;
    drop(files);

    folders.older_editor_saves(&[chat("a", &["1", "there"])])?;
    let (mut files, result) = folders.take_over()?;
    assert_eq!(result.copies, names(&["a~2"]));
    let (own, copy) = (files.load(project(), "a")?, files.load(project(), "a~2")?);
    assert_eq!(texts(&own.chat), ["1", "here"]);
    assert_eq!(own.copy_of, None);
    assert_eq!(texts(&copy.chat), ["1", "there"]);
    assert_eq!(copy.chat.id, "a~2");
    assert_eq!(copy.copy_of.as_deref(), Some("a"));
    drop(files);

    // The older editor goes on: its copy follows, until that one goes on here as well.
    folders.older_editor_saves(&[chat("a", &["1", "there", "2"])])?;
    let (mut files, result) = folders.take_over()?;
    assert_eq!(result.updated, names(&["a~2"]));
    files.save(project(), &chat("a~2", &["1", "there", "2", "here"]))?;
    assert_eq!(files.load(project(), "a~2")?.copy_of.as_deref(), Some("a"));
    drop(files);
    folders.older_editor_saves(&[chat("a", &["1", "there", "2", "3"])])?;
    let (mut files, result) = folders.take_over()?;
    assert_eq!(result.copies, names(&["a~3"]));
    assert_eq!(ids(&mut files)?.len(), 3);
    assert_eq!(texts(&files.load(project(), "a")?.chat), ["1", "here"]);
    Ok(())
}

#[test]
fn only_messages_count_as_going_on() -> TestResult {
    let folders = Folders::new()?;
    folders.older_editor_saves(&[chat("a", &["1"]), chat("b", &["1"])])?;
    let (mut files, _) = folders.take_over()?;
    files.save(project(), &chat("a", &["1", "here"]))?;
    files.rename(project(), "b", "Mine")?;
    files.set_archived(project(), "b", true)?;
    drop(files);

    let mut marked = chat("a", &["1"]);
    marked.marked = true;
    let mut continued = chat("b", &["1", "there"]);
    continued.marked = true;
    folders.older_editor_saves(&[marked, continued])?;
    let (mut files, result) = folders.take_over()?;
    assert_eq!(result.copies, names(&[]));
    assert_eq!(texts(&files.load(project(), "a")?.chat), ["1", "here"]);
    // Named and archived here, marked and continued there.
    let both = files.load(project(), "b")?.chat;
    assert_eq!(texts(&both), ["1", "there"]);
    assert_eq!(both.title, "Mine");
    assert!(both.archived && both.marked && both.title_locked);
    Ok(())
}

#[test]
fn deleted_chats_do_not_come_back() -> TestResult {
    let folders = Folders::new()?;
    folders.older_editor_saves(&[chat("a", &["1"]), chat("b", &["1"])])?;
    folders.older_editor(|store| {
        assert!(store.archive("b"));
        Ok(())
    })?;
    let (mut files, _) = folders.take_over()?;
    assert!(files.delete(project(), "a")?);
    assert!(files.delete(project(), "b")?);
    drop(files);
    folders.older_editor_saves(&[chat("a", &["1", "2"]), chat("c", &["1"])])?;
    let (mut files, result) = folders.take_over()?;
    assert_eq!(result.added, names(&["c"]));
    assert_eq!(ids(&mut files)?, ["c"]);
    Ok(())
}

/// An older editor that ends while it archives or restores a chat leaves it in both files.
#[test]
fn a_chat_in_both_old_files_counts_once() -> TestResult {
    for (name, active_time, archived) in [("archiving", 0, true), ("restoring", 1, false)] {
        let folders = Folders::new()?;
        folders.older_editor_saves(&[chat("a", &["1"])])?;
        folders.older_editor(|store| {
            assert!(store.archive("a"));
            Ok(())
        })?;
        let entry = WorkspaceChatStore::load_from(&folders.old, project());
        let entry = entry.archived_chat("a").ok_or("not archived")?;
        let mut active = chat("a", &["1", "active"]);
        active.updated_at_secs = entry.updated_at_secs + active_time;
        fs::write(
            WorkspaceChatStore::store_path_for(&folders.old, project()),
            serde_json::json!({"schema_version": 1, "last_chat_number": 0, "chats": [active]})
                .to_string(),
        )?;
        let (mut files, result) = folders.take_over()?;
        assert_eq!(result.added, names(&["a"]), "{name}");
        let taken = files.load(project(), "a")?.chat;
        assert_eq!(taken.archived, archived, "{name}");
        assert_eq!(taken.messages.len(), if archived { 1 } else { 2 }, "{name}");
    }
    Ok(())
}

#[test]
fn a_chat_deleted_in_the_older_editor_stays_here() -> TestResult {
    let folders = Folders::new()?;
    folders.older_editor_saves(&[chat("a", &["1"]), chat("b", &["1"])])?;
    drop(folders.take_over()?);
    folders.older_editor(|store| {
        assert!(store.delete_permanently("a"));
        Ok(())
    })?;
    let (mut files, _) = folders.take_over()?;
    assert_eq!(ids(&mut files)?.len(), 2);
    Ok(())
}

#[test]
fn queues_wait_until_the_user_resumes_them() -> TestResult {
    let folders = Folders::new()?;
    let mut waiting = chat("a", &["1"]);
    waiting.queue = queued("next");
    folders.older_editor_saves(&[waiting.clone(), chat("b", &["1"])])?;
    let (mut files, _) = folders.take_over()?;
    let loaded = files.load(project(), "a")?;
    assert!(loaded.queue_paused && !loaded.chat.queue.resume);
    assert_eq!(loaded.chat.queue.prompts, waiting.queue.prompts);
    assert_eq!(loaded.chat.queue.scheduled, waiting.queue.scheduled);
    assert!(!files.load(project(), "b")?.queue_paused);
    // Saving the chat does not resume it.
    files.save(project(), &waiting)?;
    let paused = files.load(project(), "a")?;
    assert!(paused.queue_paused && !paused.chat.queue.resume);
    files.resume_queue(project(), "a")?;
    let resumed = files.load(project(), "a")?;
    assert!(!resumed.queue_paused && resumed.chat.queue.resume);
    Ok(())
}

#[test]
fn everything_about_a_chat_comes_along_in_the_same_order() -> TestResult {
    let folders = Folders::new()?;
    let mut rich = chat("rich", &["1", "2"]);
    rich.marked = true;
    rich.title = String::from("Named by me");
    rich.title_locked = true;
    rich.opened_at_ms = 5;
    rich.delegation = crate::ChatDelegation::On;
    let launch: crate::ToolCallInfo = serde_json::from_value(serde_json::json!({
        "call_id": "call-1", "name": "delegate_task", "summary": "Look", "output": "Found",
        "status": "Completed", "touched_files": [],
        "subagent": crate::SubagentInfo { agent: Some(String::from("Codex")), ..Default::default() },
    }))?;
    let mut child = launch.clone();
    child.call_id = String::from("call-2");
    child.parent_call_id = Some(String::from("call-1"));
    child.subagent = None;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 2).write_to(&mut png, image::ImageFormat::Png)?;
    let first = rich.messages.first_mut().ok_or("no message")?;
    let first = Arc::make_mut(first);
    first.tool_calls = vec![launch, child];
    first.context_chips = vec![crate::ContextAttachment {
        label: String::from("Image"),
        path: PathBuf::new(),
        line_range: None,
        snippet: None,
        image: Some(crate::AttachedImage::from_bytes(png.get_ref())?),
        prompt_skill: false,
        inline_range: Some((0, 1)),
    }];
    // Saved within one second, so only the place in the file tells their order.
    let others: Vec<_> = ["d", "b", "c"].map(|id| chat(id, &["1"])).into();
    folders.older_editor_saves(&others)?;
    folders.older_editor_saves(&[rich, chat("old", &["1"])])?;
    folders.older_editor(|store| {
        assert!(store.archive("old"));
        assert!(store.rename("old", "Renamed in the archive"));
        Ok(())
    })?;

    let old = WorkspaceChatStore::load_from(&folders.old, project());
    let (mut files, _) = folders.take_over()?;
    let list = files.list(project())?.chats;
    let new_ids = |archived| -> Vec<&str> {
        let part = list.iter().filter(|chat| chat.archived == archived);
        part.map(|chat| chat.id.as_str()).collect()
    };
    let old_ids: Vec<_> = old.active_chats().iter().map(|c| c.id.as_str()).collect();
    assert_eq!(new_ids(false), old_ids);
    assert_eq!(new_ids(true), ["old"]);
    for chat in old.active_chats() {
        assert_eq!(&files.load(project(), &chat.id)?.chat, chat);
    }
    let archived = old.archived_chat("old").ok_or("not archived")?;
    let archived = archived.load_from(&folders.old, project())?;
    assert_eq!(archived.title, "Renamed in the archive");
    assert_eq!(files.load(project(), "old")?.chat, archived);
    Ok(())
}

#[test]
fn the_title_counter_goes_on() -> TestResult {
    let folders = Folders::new()?;
    folders.older_editor(|store| {
        for _ in 0..4 {
            store.next_chat_title();
        }
        Ok(())
    })?;
    let mut numbered = chat("a", &["1"]);
    numbered.title = String::from("#6");
    folders.older_editor_saves(&[numbered])?;
    let (mut files, _) = folders.take_over()?;
    assert!(files.delete(project(), "a")?);
    assert_eq!(files.next_chat_title(project())?, "#7");
    Ok(())
}

#[test]
fn a_damaged_chat_here_is_fetched_from_the_old_folder_again() -> TestResult {
    let folders = Folders::new()?;
    folders.older_editor_saves(&[chat("a", &["1"])])?;
    age(&folders.old)?;
    let (mut files, _) = folders.take_over()?;
    let dir = folders.new.join("projects").join(project_key(project()));
    fs::write(dir.join(chat_file_name("a")), b"garbage")?;
    assert_eq!(ids(&mut files)?, [] as [&str; 0]);
    let result = files.take_over(&folders.old, project())?;
    assert_eq!(result.added, names(&["a"]));
    Ok(())
}

#[test]
fn a_different_chat_with_the_same_id_is_not_replaced() -> TestResult {
    let folders = Folders::new()?;
    ChatFiles::open(&folders.new)?.save(project(), &chat("a", &["here"]))?;
    folders.older_editor_saves(&[chat("a", &["there"])])?;
    let (mut files, result) = folders.take_over()?;
    assert_eq!(result.copies, names(&["a~2"]));
    assert_eq!(texts(&files.load(project(), "a")?.chat), ["here"]);
    assert_eq!(texts(&files.load(project(), "a~2")?.chat), ["there"]);
    Ok(())
}

#[test]
fn all_projects_are_taken_over_even_when_their_folders_are_gone() -> TestResult {
    let folders = Folders::new()?;
    let other = Path::new("/work/other");
    folders.older_editor_saves(&[chat("a", &["1"])])?;
    let mut store = WorkspaceChatStore::default();
    store.upsert(chat("b", &["1"]));
    store.save_to(&folders.old, other)?;
    fs::write(folders.old.join("chat-recoveryX.json"), b"garbage")?;
    let mut files = ChatFiles::open(&folders.new)?;
    let result = files.take_over_all(&folders.old)?;
    assert_eq!(result.added.len(), 2);
    assert_eq!(files.list(other)?.chats.len(), 1);
    assert_eq!(files.take_problems(), []);
    let nothing = files.take_over_all(&folders.new.join("missing"))?;
    assert_eq!(nothing, Takeover::default());
    Ok(())
}

/// Files with this content in the old folder, and what is taken over of them.
#[test]
fn unusual_old_files_lose_nothing_and_bring_nothing_back() -> TestResult {
    use serde_json::json;

    let archived = |id: &str| {
        let mut chat = chat(id, &["1"]);
        chat.archived = true;
        chat
    };
    let foreign = json!({"id": "f", "provider": "future", "messages": [{"text": {"new": 1}}],
        "queue": {"steps": 3}});
    let list = |chats: serde_json::Value| {
        json!({"schema_version": 1, "last_chat_number": 0, "chats": chats}).to_string()
    };
    let empty_index = list(json!([]));
    let missing = json!([{"id": "m", "title": "Gone", "updated_at_secs": 1,
        "transcript": {"chat_hash": 1, "timestamp": 1, "process": 1, "sequence": 1}}]);
    let split = list(json!([archived("x"), archived("y")]));
    let newer = r#"{"schema_version":2,"chats":[]}"#.to_owned();
    // Name, active file, split archive, index, chats, chats of unknown providers, problems.
    let cases = [
        (
            "unknown shape",
            list(json!([foreign])),
            None,
            None,
            vec![],
            1,
            0,
        ),
        (
            "archived by 1.4 next to an index",
            list(json!([archived("x")])),
            None,
            Some(empty_index.clone()),
            vec!["x"],
            0,
            0,
        ),
        (
            "deleted since the split archive",
            list(json!([])),
            Some(split.clone()),
            Some(empty_index),
            vec![],
            0,
            0,
        ),
        (
            "missing transcript",
            list(json!([chat("a", &["1"])])),
            None,
            Some(list(missing)),
            vec!["a"],
            0,
            1,
        ),
        (
            "cut off split archive",
            list(json!([])),
            split.get(..split.len() - 100).map(str::to_owned),
            None,
            vec!["x"],
            0,
            1,
        ),
        (
            "newer index",
            list(json!([])),
            Some(split),
            Some(newer),
            vec![],
            0,
            1,
        ),
    ];
    for (name, active, split, index, known, unknown, problems) in cases {
        let folders = Folders::new()?;
        fs::create_dir_all(&folders.old)?;
        let key = project_key(project());
        for (suffix, text) in [
            ("json", Some(active)),
            ("archive.json", split),
            ("archive-index.json", index),
        ] {
            if let Some(text) = text {
                fs::write(folders.old.join(format!("{key}.{suffix}")), text)?;
            }
        }
        let (mut files, _) = folders.take_over()?;
        assert_eq!(files.take_problems().len(), problems, "{name}");
        assert_eq!(ids(&mut files)?, known, "{name}");
        let list = files.list(project())?;
        assert_eq!(list.unknown_provider.len(), unknown, "{name}");
    }
    Ok(())
}

/// A folder in place of the index is an index that cannot be read, on every system.
#[test]
fn an_unreadable_index_stops_the_takeover_until_it_can_be_read() -> TestResult {
    let folders = Folders::new()?;
    folders.older_editor_saves(&[chat("a", &["1"])])?;
    age(&folders.old)?;
    let index = WorkspaceChatStore::archive_path_for(&folders.old, project());
    fs::create_dir(&index)?;
    let (mut files, result) = folders.take_over()?;
    assert_eq!(result, Takeover::default());
    let problems = files.take_problems();
    assert!(
        matches!(problems.as_slice(), [problem] if problem.kind == ProblemKind::Unreadable),
        "{problems:?}"
    );
    drop(files);
    fs::remove_dir(&index)?;
    assert_eq!(folders.take_over()?.1.added, names(&["a"]));
    Ok(())
}

#[test]
fn a_message_sent_again_here_stays_known_as_being_sent() -> TestResult {
    let folders = Folders::new()?;
    folders.older_editor_saves(&[chat("a", &["1"])])?;
    let (mut files, _) = folders.take_over()?;
    let mut here = files.load(project(), "a")?.chat;
    here.remote_session_id = Some(String::from("here"));
    files.save_before_sending(project(), &here, 1)?;
    drop(files);
    let mut marked = chat("a", &["1"]);
    marked.marked = true;
    folders.older_editor_saves(&[marked])?;
    let (mut files, _) = folders.take_over()?;
    let loaded = files.load(project(), "a")?;
    assert_eq!(loaded.being_sent, [1]);
    assert_eq!(loaded.chat.remote_session_id.as_deref(), Some("here"));
    assert!(loaded.chat.marked);
    drop(files);
    folders.older_editor_saves(&[chat("a", &["1", "there"])])?;
    assert_eq!(folders.take_over()?.1.copies, names(&["a~2"]));
    Ok(())
}

#[test]
fn a_copy_does_not_go_on_in_the_session_of_its_original() -> TestResult {
    let folders = Folders::new()?;
    let with_session = |texts: &[&str]| {
        let mut chat = chat("a", texts);
        chat.remote_session_id = Some(String::from("session"));
        chat
    };
    folders.older_editor_saves(&[with_session(&["1"])])?;
    let (mut files, _) = folders.take_over()?;
    files.save(project(), &with_session(&["1", "here"]))?;
    drop(files);
    // Also when the copy follows the older editor.
    for texts in [&["1", "there"][..], &["1", "there", "2"]] {
        folders.older_editor_saves(&[with_session(texts)])?;
        let (mut files, _) = folders.take_over()?;
        let (own, copy) = (files.load(project(), "a")?, files.load(project(), "a~2")?);
        assert_eq!(own.chat.remote_session_id.as_deref(), Some("session"));
        assert!(!own.chat.needs_history_handoff);
        assert_eq!(copy.chat.remote_session_id, None);
        assert!(copy.chat.needs_history_handoff);
    }
    Ok(())
}

#[test]
fn import_excludes_unopened_legacy_projects_and_retired_sessions() -> TestResult {
    let folders = Folders::new()?;
    let mut original = chat("a", &["hello"]);
    original.remote_session_id = Some("legacy".into());
    folders.older_editor_saves(&[original])?;
    let mut files = ChatFiles::open(&folders.new)?;
    assert!(files.import_exclusions(&folders.old)?.contains("legacy"));
    let mut saved = files.load(project(), "a")?.chat;
    for id in ["second", "third"] {
        saved.previous_remote_session_id = saved.remote_session_id.replace(id.into());
        files.save(project(), &saved)?;
    }
    drop(files);
    let mut reopened = ChatFiles::open(&folders.new)?;
    let ids = reopened.import_exclusions(&folders.old)?;
    for id in ["legacy", "second", "third"] {
        assert!(ids.contains(id), "{id}");
    }
    Ok(())
}
