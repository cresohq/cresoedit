//! Editors and the real chat manager, each manager in a process of its own.
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "tests may block on files and processes"
)]

#[expect(dead_code, reason = "`going_on.rs` uses the rest")]
mod support;

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use creso_agents::ChatMessageRole;
use creso_chats_client::connection::LineEnd;
use creso_chats_client::protocol::{ChatAction, Command, SendMode};
use creso_chats_client::store::StoreError;
use creso_chats_client::words::ChatError;
use creso_manager::PROTOCOL;

use support::*;

#[test]
fn chats_and_agents_live_in_the_manager_and_end_with_the_last_editor() -> TestResult {
    let user = User::new()?;
    let mut editor = Editor::start(&user)?;
    editor.start_chat(&user)?;
    let sent = editor.send("Hello")?;
    editor.answer(sent)??;
    editor.until("the answer", |editor| {
        editor.texts(ChatMessageRole::Assistant) == ["Answer to Hello"] && is_idle(editor)
    })?;
    assert_eq!(user.agents().len(), 1);
    drop(editor);
    wait_until("the end of the manager", || user.manager().is_none())?;
    assert!(user.agents().is_empty(), "an agent stays behind");

    let mut again = Editor::start(&user)?;
    again.read(&user)?;
    assert_eq!(again.texts(ChatMessageRole::User), ["Hello"]);
    assert_eq!(again.texts(ChatMessageRole::Assistant), ["Answer to Hello"]);
    Ok(())
}

#[test]
fn a_manager_killed_at_any_moment_loses_and_repeats_nothing() -> TestResult {
    const ROUNDS: u64 = 12;
    let user = User::new()?;
    let mut editor = Editor::start(&user)?;
    editor.start_chat(&user)?;
    // A chat is saved with its first message. Killed before that, there is none to come back to.
    let sent = editor.send("first")?;
    editor.answer(sent)??;
    editor.until("the first answer", is_idle)?;
    let mut confirmed = vec![String::from("first")];
    // Different in every run, and in the output when it fails.
    let seed = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .subsec_micros();
    for round in 0..ROUNDS {
        let text = format!("message-{round}");
        let sent = editor.send(&text)?;
        // Half of them while the message is saved and sent, the others while the agent works.
        let longest = if round % 2 == 0 { 5_000 } else { 40_000 };
        let pause = (u64::from(seed) + round * 7919) % longest;
        let end = Instant::now() + Duration::from_micros(pause);
        while Instant::now() < end {
            editor.hear();
            thread::sleep(Duration::from_micros(200));
        }
        kill(user.manager().ok_or("no manager")?);
        editor.until("the end of the connection", |editor| editor.end.is_some())?;
        assert_eq!(editor.end, Some(LineEnd::Lost));
        editor.start_again(&user)?;
        if matches!(editor.answers.remove(&sent), Some(Ok(_))) {
            confirmed.push(text);
        }
        editor.read(&user)?;
        editor.until("rest", |editor| {
            editor.chat().is_some_and(|chat| !chat.run_state.is_busy())
        })?;
    }
    let chat = editor.chat().ok_or("no chat")?;
    let mut known = editor.texts(ChatMessageRole::User);
    known.extend(chat.prompt_queue.iter().map(|prompt| prompt.text.clone()));
    for text in &confirmed {
        let count = known.iter().filter(|known| *known == text).count();
        assert_eq!(
            count, 1,
            "{text} of {confirmed:?} in {known:?}, seed {seed}"
        );
    }
    let log = user.log();
    for round in 0..ROUNDS {
        let line = format!("prompt message-{round}");
        let count = log.iter().filter(|logged| **logged == line).count();
        assert!(
            count <= 1,
            "{line} reached the agent {count} times, seed {seed}"
        );
    }
    drop(editor);
    wait_until("the end of the manager", || user.manager().is_none())?;
    wait_until("the end of the agents", || user.agents().is_empty())
}

#[test]
fn two_editors_see_the_same_and_only_one_answers_a_question() -> TestResult {
    let user = User::new()?;
    let mut first = Editor::start(&user)?;
    first.start_chat(&user)?;
    let mut second = Editor::start(&user)?;
    second.read(&user)?;
    first.send("ask me")?;
    for editor in [&mut first, &mut second] {
        editor.until("the question", |editor| {
            editor
                .chat()
                .is_some_and(|chat| chat.pending_permission.is_some())
        })?;
    }
    let mut asked = Vec::new();
    for (editor, option) in [(&mut first, "yes"), (&mut second, "no")] {
        let chat = editor
            .chat()
            .and_then(|chat| chat.pending_permission.as_ref());
        let request_id = chat
            .map(|asked| asked.request_id.clone())
            .ok_or("no question")?;
        let option_id = option.into();
        asked.push(editor.act(ChatAction::AnswerPermission {
            request_id,
            option_id,
        })?);
    }
    let mut answers = Vec::new();
    for (editor, number) in [&mut first, &mut second].into_iter().zip(asked) {
        answers.push(editor.answer(number)?);
        editor.until("the end of the turn", |editor| {
            is_idle(editor) && editor.texts(ChatMessageRole::Assistant) == ["Thank you"]
        })?;
    }
    let refused = answers
        .iter()
        .filter(|answer| **answer == Err(ChatError::AlreadyAnswered));
    assert_eq!(refused.count(), 1, "{answers:?}");
    let log = user.log();
    let given = log.iter().filter(|line| line.starts_with("answer "));
    assert_eq!(given.count(), 1, "{log:?}");

    // The chats go on for the other editor when one ends.
    drop(first);
    let sent = second.send("Still there")?;
    second.answer(sent)??;
    second.until("the answer", |editor| {
        editor
            .texts(ChatMessageRole::Assistant)
            .iter()
            .any(|text| text == "Answer to Still there")
    })
}

#[test]
fn a_newer_editor_waits_for_the_agents_and_an_older_one_needs_the_update() -> TestResult {
    let user = User::new()?;
    let mut old = Editor::start(&user)?;
    old.start_chat(&user)?;
    let asked = old.send("ask me")?;
    old.answer(asked)??;
    old.until("the question", |editor| {
        editor
            .chat()
            .is_some_and(|chat| chat.pending_permission.is_some())
    })?;
    // The manager looks for work with a pause.
    thread::sleep(Duration::from_secs(1));

    let mut new = Editor::of_version(&user, PROTOCOL + 1)?;
    new.until("the wait", |editor| editor.waited)?;
    assert!(old.end.is_none(), "the agent works");
    let chat = old.chat().and_then(|chat| chat.pending_permission.as_ref());
    let request_id = chat
        .map(|asked| asked.request_id.clone())
        .ok_or("no question")?;
    old.act(ChatAction::AnswerPermission {
        request_id,
        option_id: "yes".into(),
    })?;
    new.read(&user)?;
    assert_eq!(new.texts(ChatMessageRole::Assistant), ["Thank you"]);
    old.until("the end of the old manager", |editor| editor.end.is_some())?;

    let mut old = Editor::start(&user)?;
    old.until("the refusal", |editor| editor.end.is_some())?;
    assert!(
        matches!(old.end, Some(LineEnd::UpdateThisProgram(_))),
        "{:?}",
        old.end
    );
    Ok(())
}

#[test]
fn chats_of_a_newer_version_stay_as_they_are() -> TestResult {
    let user = User::new()?;
    let folder = user.data().join("chats");
    std::fs::create_dir_all(&folder)?;
    let marker = folder.join("store.json");
    std::fs::write(&marker, r#"{"format":99}"#)?;
    let files = |folder: &Path| std::fs::read_dir(folder).map(Iterator::count);

    let mut editor = Editor::start(&user)?;
    editor.until("the error", |editor| {
        editor
            .load_state()
            .is_some_and(|(_, error)| error == Some(StoreError::NewerVersion))
    })?;
    assert_eq!(std::fs::read_to_string(&marker)?, r#"{"format":99}"#);
    assert_eq!(files(&folder)?, 1);
    Ok(())
}

/// Such folders and files are opened now and then, and the other agents have to go on.
#[test]
fn a_path_that_is_no_text_is_refused_and_ends_nothing() -> TestResult {
    use std::os::unix::ffi::OsStrExt as _;

    let user = User::new()?;
    let mut editor = Editor::start(&user)?;
    editor.start_chat(&user)?;
    let path = PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/\xff"));
    let open = Command::OpenProject {
        project: path.clone(),
        viewer: 2,
    };
    let opened = editor.request(open)?;
    assert_eq!(editor.answer(opened)?, Err(ChatError::PathNotText));

    // What only shows at once goes away again.
    let file = creso_agents::ContextAttachment {
        label: String::from("file"),
        path,
        line_range: None,
        snippet: None,
        image: None,
        prompt_skill: false,
        inline_range: None,
    };
    let sent = editor.act(ChatAction::Send {
        text: "lost".into(),
        attachments: vec![file],
        mode: SendMode::Next,
        unasked: false,
    })?;
    assert_eq!(editor.answer(sent)?, Err(ChatError::PathNotText));
    assert_eq!(editor.texts(ChatMessageRole::User), [] as [&str; 0]);

    let sent = editor.send("Hello")?;
    editor.answer(sent)??;
    editor.until("the answer", |editor| {
        editor.texts(ChatMessageRole::Assistant) == ["Answer to Hello"]
    })?;
    assert_eq!(editor.end, None);
    Ok(())
}
