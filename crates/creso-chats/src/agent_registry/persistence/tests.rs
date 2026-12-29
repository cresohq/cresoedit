//! The order of saving, and what happens to chats that cannot be saved.

use std::error::Error;
use std::path::Path;

use creso_agents::{ChatMessageRole, ProviderId};

use super::*;
use crate::agent_panel::AgentSessionState;

type TestResult = Result<(), Box<dyn Error>>;

const PROJECT: &str = "/work/example";

fn chat(id: &str, messages: usize) -> StoredChat {
    let mut session = AgentSessionState::new(
        1,
        id.to_owned(),
        PROJECT.into(),
        ProviderId::Codex,
        None,
        None,
        String::from("#1"),
    );
    for _ in 0..messages {
        session.push_message(ChatMessageRole::User, "hello".into(), Vec::new(), false);
    }
    session.to_stored_chat(false)
}

fn save(id: &str, messages: usize) -> Job {
    Job::Save(Save {
        project: PROJECT.into(),
        chat: Box::new(chat(id, messages)),
        settled: Vec::new(),
        before_sending: None,
    })
}

fn delete(id: &str) -> Job {
    Job::Delete {
        project: PROJECT.into(),
        chat_id: id.to_owned(),
    }
}

fn shared(folder: &Path) -> Shared {
    Shared {
        folders: ChatFolders::inside(folder),
        files: Mutex::new(None),
        patience: Duration::ZERO,
        waits_until: OnceLock::new(),
        queue: Mutex::default(),
    }
}

/// Runs `jobs` and returns the chats that are saved then, with their number of messages.
fn saved(shared: &Shared, jobs: Vec<Job>) -> Result<Vec<(String, usize)>, Box<dyn Error>> {
    for job in jobs {
        shared.queue().add(job);
    }
    let (answer, loaded) = async_channel::bounded(1);
    shared.queue().add(Job::Load(PROJECT.into(), answer));
    shared.drain();
    let loaded = loaded.try_recv()?;
    assert_eq!(loaded.error, None);
    let chats = loaded.chats.into_iter();
    let mut chats: Vec<_> = chats
        .map(|saved| (saved.chat.id, saved.chat.messages.len()))
        .collect();
    chats.sort();
    Ok(chats)
}

#[test]
fn a_waiting_chat_is_written_once_with_its_latest_state() {
    let mut queue = Queue::default();
    let counts = |queue: &Queue| {
        let jobs = queue.jobs.iter();
        jobs.map(|job| match job {
            Job::Save(save) => save.chat.messages.len(),
            _ => 0,
        })
        .collect::<Vec<_>>()
    };
    queue.add(save("a", 1));
    queue.add(save("b", 1));
    queue.add(save("a", 2));
    assert_eq!(counts(&queue), [2, 1]);
    // A deletion in between stays in between.
    queue.add(delete("a"));
    queue.add(save("a", 3));
    assert_eq!(counts(&queue), [2, 1, 0, 3]);
}

#[test]
fn a_message_on_its_way_is_saved_as_such_before_anything_newer() {
    let mut queue = Queue::default();
    let (answer, _saved) = async_channel::bounded(1);
    let mut sending = chat("a", 1);
    sending.title = String::from("sending");
    queue.add(Job::Save(Save {
        project: PROJECT.into(),
        chat: Box::new(sending),
        settled: vec![7],
        before_sending: Some((1, answer)),
    }));
    queue.add(save("a", 2));
    assert_eq!(queue.jobs.len(), 2);
}

#[test]
fn a_deleted_chat_does_not_come_back_by_a_late_save() -> TestResult {
    let folder = tempfile::tempdir()?;
    let shared = shared(folder.path());
    let jobs = vec![save("a", 1), save("b", 1), delete("a"), save("a", 2)];
    assert_eq!(saved(&shared, jobs)?, [("b".to_owned(), 1)]);
    let written = std::mem::take(&mut shared.queue().written);
    assert!(written.iter().all(|written| written.result.is_ok()));
    Ok(())
}

/// Runs `jobs` while nothing can be created in the store, like on a full disk.
fn on_a_full_disk<T>(
    shared: &Shared,
    jobs: Vec<Job>,
    then: impl FnOnce() -> Result<T, Box<dyn Error>>,
) -> Result<T, Box<dyn Error>> {
    let (room, away) = (
        shared.folders.chats.join("tmp"),
        shared.folders.chats.join("away"),
    );
    std::fs::rename(&room, &away)?;
    std::fs::write(&room, "")?;
    for job in jobs {
        shared.queue().add(job);
    }
    shared.drain();
    let result = then()?;
    std::fs::remove_file(&room)?;
    std::fs::rename(&away, &room)?;
    Ok(result)
}

#[test]
fn a_project_that_is_opened_again_has_what_could_not_be_saved() -> TestResult {
    let folder = tempfile::tempdir()?;
    let shared = shared(folder.path());
    let earlier = vec![save("a", 1), save("gone", 1)];
    assert_eq!(saved(&shared, earlier)?.len(), 2);

    let later = vec![save("a", 2), save("b", 1), delete("gone")];
    let expected = [("a".to_owned(), 2), ("b".to_owned(), 1)];
    let loaded = on_a_full_disk(&shared, later, || {
        let (answer, loaded) = async_channel::bounded(1);
        shared.queue().add(Job::Load(PROJECT.into(), answer));
        shared.drain();
        Ok(loaded.try_recv()?)
    })?;
    let chats = loaded.chats.iter();
    let mut chats: Vec<_> = chats
        .map(|saved| (saved.chat.id.clone(), saved.chat.messages.len()))
        .collect();
    chats.sort();
    assert_eq!(chats, expected);
    let mut unsaved: Vec<_> = loaded.unsaved.iter().map(|(chat, _)| chat).collect();
    unsaved.sort();
    assert_eq!(unsaved, ["a", "b"], "the user hears about them");

    // Loading alone tries it again.
    assert_eq!(saved(&shared, Vec::new())?, expected);
    assert!(!shared.requeue_unsaved());
    Ok(())
}

#[test]
fn a_message_that_cannot_be_saved_keeps_the_notes_about_earlier_ones() -> TestResult {
    let folder = tempfile::tempdir()?;
    let shared = shared(folder.path());
    let sending = |messages, message, settled| {
        let (answer, saved) = async_channel::bounded(1);
        let job = Job::Save(Save {
            project: PROJECT.into(),
            chat: Box::new(chat("a", messages)),
            settled,
            before_sending: Some((message, answer)),
        });
        (job, saved)
    };
    let (first, _) = sending(1, 1, Vec::new());
    saved(&shared, vec![first])?;
    let (second, answer) = sending(2, 2, vec![1]);
    let refused = on_a_full_disk(&shared, vec![second], || Ok(answer.try_recv()?))?;
    assert!(refused.is_err());

    // The logic takes the message back and saves the chat again.
    shared.queue().add(save("a", 1));
    let (answer, loaded) = async_channel::bounded(1);
    shared.queue().add(Job::Load(PROJECT.into(), answer));
    shared.drain();
    let chats = loaded.try_recv()?.chats;
    let being_sent: Vec<_> = chats.iter().map(|saved| &saved.being_sent).collect();
    assert_eq!(being_sent, [&[] as &[u64]], "the agent has the first one");
    Ok(())
}

#[test]
fn a_chat_that_could_not_be_saved_is_kept_until_it_is() -> TestResult {
    let folder = tempfile::tempdir()?;
    let shared = shared(folder.path());
    assert_eq!(saved(&shared, vec![save("a", 1)])?, [("a".to_owned(), 1)]);
    on_a_full_disk(&shared, vec![save("a", 2), save("b", 1)], || Ok(()))?;
    assert_eq!(shared.queue().unsaved.len(), 2);

    // A newer version takes the place of the unsaved one.
    shared.queue().add(save("a", 3));
    assert_eq!(shared.queue().unsaved.len(), 1);
    assert!(shared.requeue_unsaved());
    let chats = saved(&shared, Vec::new())?;
    assert_eq!(chats, [("a".to_owned(), 3), ("b".to_owned(), 1)]);
    Ok(())
}

#[test]
fn another_program_with_the_chats_open_is_named_as_the_reason() -> TestResult {
    let folder = tempfile::tempdir()?;
    let other = ChatFiles::open(&ChatFolders::inside(folder.path()).chats)?;
    let shared = shared(folder.path());
    let load = || -> Result<LoadedChats, Box<dyn Error>> {
        let (answer, loaded) = async_channel::bounded(1);
        shared.queue().add(Job::Load(PROJECT.into(), answer));
        shared.drain();
        Ok(loaded.try_recv()?)
    };
    assert_eq!(load()?.error, Some(StoreError::InUse));
    drop(other);
    assert_eq!(load()?.error, None, "it works once the other one ended");
    Ok(())
}

/// The system can let go of the connections of a killed manager before its files.
#[test]
#[expect(clippy::disallowed_methods, reason = "a test may wait")]
fn chats_are_loaded_once_a_killed_manager_is_gone() -> TestResult {
    let folder = tempfile::tempdir()?;
    let killed = ChatFiles::open(&ChatFolders::inside(folder.path()).chats)?;
    let shared = Shared {
        patience: Duration::from_secs(20),
        ..shared(folder.path())
    };
    let gone = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        drop(killed);
    });
    assert_eq!(saved(&shared, vec![save("a", 1)])?, [("a".into(), 1)]);
    assert!(gone.join().is_ok());
    Ok(())
}

#[test]
fn chats_of_an_ssh_project_need_no_connection() -> TestResult {
    assert!(workspace_dir_exists(Path::new("ssh://devbox/srv/app")));
    let folder = tempfile::tempdir()?;
    assert!(!workspace_dir_exists(&folder.path().join("unplugged")));
    Ok(())
}

#[test]
fn chats_go_along_with_a_renamed_folder() -> TestResult {
    let folder = tempfile::tempdir()?;
    let (from, to) = (folder.path().join("old"), folder.path().join("new"));
    std::fs::create_dir_all(&from)?;
    let shared = shared(folder.path());
    let run = |job: &dyn Fn(Answer<Result<(), StoreError>>) -> Job| {
        let (answer, done) = async_channel::bounded(1);
        shared.queue().add(job(answer));
        shared.drain();
        done.try_recv()
    };
    let begin = |answer| Job::BeginMove {
        projects: vec![FolderMove::new(&from, &to)],
        folders: Vec::new(),
        answer,
    };
    let count = |project: &Path| -> Result<usize, Box<dyn Error>> {
        let (answer, loaded) = async_channel::bounded(1);
        shared.queue().add(Job::Load(project.into(), answer));
        shared.drain();
        Ok(loaded.try_recv()?.chats.len())
    };
    shared.queue().add(Job::Save(Save {
        project: from.clone(),
        chat: Box::new(chat("a", 1)),
        settled: Vec::new(),
        before_sending: None,
    }));
    // A folder that kept its name keeps its chats.
    assert_eq!(run(&begin)?, Ok(()));
    assert_eq!(run(&Job::FinishMove)?, Ok(()));
    assert_eq!((count(&from)?, count(&to)?), (1, 0));

    assert_eq!(run(&begin)?, Ok(()));
    std::fs::rename(&from, &to)?;
    // The program ends before it could finish. The next one does.
    *shared.files.lock().unwrap_or_else(PoisonError::into_inner) = None;
    assert_eq!((count(&from)?, count(&to)?), (0, 1));
    Ok(())
}
