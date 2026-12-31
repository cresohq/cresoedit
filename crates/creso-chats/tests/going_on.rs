//! The real chat manager without an editor, and while its program is replaced.
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "tests may block on files and processes"
)]

#[expect(dead_code, reason = "`manager.rs` uses the rest")]
mod support;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, SystemTime};

use creso_agents::ChatMessageRole;
use creso_chats_client::protocol::{ChatAction, SendMode};
use creso_history::{HistoryLimits, HistoryStore, TurnRef};
use support::*;

fn plan(editor: &mut Editor, text: &str, after: Duration) -> TestResult {
    let number = editor.act(ChatAction::Send {
        text: text.into(),
        attachments: Vec::new(),
        mode: SendMode::At(SystemTime::now() + after),
        unasked: false,
    })?;
    editor.answer(number)??;
    Ok(())
}

fn count(user: &User, line: &str) -> usize {
    user.log().iter().filter(|logged| *logged == line).count()
}

#[test]
fn an_agent_finishes_its_answer_without_an_editor() -> TestResult {
    let user = User::new()?;
    let mut editor = Editor::start(&user)?;
    editor.start_chat(&user)?;
    let sent = editor.send("slow one")?;
    editor.answer(sent)??;
    drop(editor);
    thread::sleep(Duration::from_millis(200));
    assert!(user.manager().is_some(), "the agent works");
    // Then nothing is left to do.
    wait_until("the end of the manager", || user.manager().is_none())?;
    assert!(user.agents().is_empty(), "an agent stays behind");

    let mut again = Editor::start(&user)?;
    again.read(&user)?;
    let answer = again.texts(ChatMessageRole::Assistant);
    assert_eq!(answer, ["Answer to slow one"]);
    Ok(())
}

#[test]
fn a_question_waits_for_the_next_editor() -> TestResult {
    let user = User::new()?;
    let mut editor = Editor::start(&user)?;
    editor.start_chat(&user)?;
    let sent = editor.send("ask me")?;
    editor.answer(sent)??;
    let asks = |editor: &Editor| {
        let chat = editor.chat();
        chat.is_some_and(|chat| chat.pending_permission.is_some())
    };
    editor.until("the question", asks)?;
    let manager = user.manager();
    drop(editor);
    thread::sleep(Duration::from_secs(2));
    assert_eq!(user.manager(), manager);

    let mut again = Editor::start(&user)?;
    again.read(&user)?;
    again.until("the question", asks)?;
    let chat = again
        .chat()
        .and_then(|chat| chat.pending_permission.as_ref());
    let request_id = chat.map(|asked| asked.request_id.clone());
    again.act(ChatAction::AnswerPermission {
        request_id: request_id.ok_or("no question")?,
        option_id: "yes".into(),
    })?;
    again.until("the answer", |editor| {
        editor.texts(ChatMessageRole::Assistant) == ["Thank you"]
    })
}

/// Whether `text` is in any file below `folder`.
fn is_on_disk(folder: &Path, text: &str) -> bool {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).any(|path| {
        if path.is_dir() {
            is_on_disk(&path, text)
        } else {
            // Sockets cannot be read.
            fs::read(&path).is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(text))
        }
    })
}

#[test]
fn an_update_without_an_editor_keeps_what_was_planned() -> TestResult {
    let user = User::new()?;
    let program = installed(&user)?;
    let log = user.path("log");
    let log = log.to_str().ok_or("no text")?;
    let environment = [("PROBE_KEY", "very-secret"), ("PROBE_LOG", log)];
    let mut editor = Editor::that_is(&user, &program, &environment)?;
    editor.start_chat(&user)?;
    let sent = editor.send("Hello")?;
    editor.answer(sent)??;
    editor.until("the answer", is_idle)?;
    plan(&mut editor, "planned", Duration::from_secs(5))?;
    let old = user.manager().ok_or("no manager")?;
    drop(editor);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(user.manager(), Some(old), "a message is planned");

    update(&program)?;
    wait_until("the new version", || {
        user.manager().is_some_and(|manager| manager != old)
            && !processes("--chat-manager").contains(&old)
    })?;
    wait_until("the planned message", || {
        count(&user, "prompt planned") == 1
    })?;
    // A new version that starts slowly sends the message at once: its agent tells who it was.
    let log = user.log();
    let by_old = format!("started by {old}");
    let agents = log.iter().filter(|line| line.starts_with("started by "));
    let by_old: Vec<bool> = agents.map(|line| *line == by_old).collect();
    assert_eq!(by_old, [true, false], "it changed first");
    wait_until("the end of the manager", || user.manager().is_none())?;
    assert_eq!(count(&user, "prompt planned"), 1);
    // The new one had the environment of the editor that was gone, and not from a file.
    assert_eq!(count(&user, "key very-secret"), 2);
    fs::remove_file(user.path("log"))?;
    assert!(!is_on_disk(user.0.path(), "very-secret"));
    Ok(())
}

#[test]
fn an_update_waits_for_the_agent_that_works() -> TestResult {
    let user = User::new()?;
    let program = installed(&user)?;
    let mut editor = Editor::that_is(&user, &program, &[])?;
    editor.start_chat(&user)?;
    let sent = editor.send("slow slow")?;
    editor.answer(sent)??;
    wait_until("the agent", || count(&user, "prompt slow slow") == 1)?;
    let old = user.manager().ok_or("no manager")?;
    update(&program)?;
    editor.until("the end of the old one", |editor| editor.end.is_some())?;
    editor.start_again_with(&user, &program)?;
    editor.read(&user)?;
    let answer = editor.texts(ChatMessageRole::Assistant);
    assert_eq!(answer, ["Answer to slow slow"]);
    assert_eq!(count(&user, "prompt slow slow"), 1);
    wait_until("the end of the old process", || {
        !processes("--chat-manager").contains(&old)
    })
}

/// The agent may still be starting: then the next version sends the message.
#[test]
fn a_message_right_before_an_update_is_answered_once() -> TestResult {
    for pause in [0, 900, 1000, 1100] {
        let user = User::new()?;
        let program = installed(&user)?;
        let mut editor = Editor::that_is(&user, &program, &[])?;
        editor.start_chat(&user)?;
        let chat = editor.chat().map(|chat| chat.chat_id.clone());
        update(&program)?;
        thread::sleep(Duration::from_millis(pause));
        // The old one may end before it hears or answers it: then the user has it back.
        let sent = editor.send("Hello")?;
        editor.until("an answer or the end", |editor| {
            editor.answers.contains_key(&sent) || editor.end.is_some()
        })?;
        let was_taken = matches!(editor.answers.remove(&sent), Some(Ok(_)));
        editor.until("the end of the old one", |editor| editor.end.is_some())?;
        editor.start_again_with(&user, &program)?;
        editor.read(&user)?;
        // It is still there when nothing was sent yet.
        assert_eq!(editor.chat().map(|chat| chat.chat_id.clone()), chat);
        if was_taken {
            editor.until("the answer", |editor| {
                editor.texts(ChatMessageRole::Assistant) == ["Answer to Hello"]
            })?;
            assert_eq!(count(&user, "prompt Hello"), 1, "after {pause} ms");
        } else {
            thread::sleep(Duration::from_secs(1));
            assert_eq!(count(&user, "prompt Hello"), 0, "after {pause} ms");
        }
    }
    Ok(())
}

#[test]
fn what_an_agent_changed_without_an_editor_can_be_undone() -> TestResult {
    let user = User::new()?;
    for file in ["a.txt", "b.txt"] {
        fs::write(user.project().join(file), "mine\n")?;
    }
    let mut editor = Editor::start(&user)?;
    editor.start_chat(&user)?;
    let sent = editor.send("edit both")?;
    editor.answer(sent)??;
    // This editor does not record. It is gone before the second file changes.
    let text = |file: &str| fs::read_to_string(user.project().join(file)).unwrap_or_default();
    wait_until("the first change", || text("a.txt") == "agent\n")?;
    editor.read(&user)?;
    let chat = editor.chat().ok_or("no chat")?;
    let turn = TurnRef {
        chat_id: chat.chat_id.clone(),
        prompt_id: chat.messages.first().ok_or("no prompt")?.id,
    };
    drop(editor);
    wait_until("the second change", || text("b.txt") == "agent\n")?;
    wait_until("the end of the manager", || user.manager().is_none())?;

    let folder = user.data().join("history");
    let store = HistoryStore::new(&user.project(), &folder, HistoryLimits::default());
    let plan = store.plan_turn_revert(&turn, &BTreeSet::new())?;
    let missed: Vec<_> = plan.conflicts().iter().map(|file| &file.path).collect();
    assert_eq!(missed, [Path::new("a.txt")], "nobody saw it");
    store.apply_revert(plan, &BTreeSet::new());
    assert_eq!(
        (text("a.txt"), text("b.txt")),
        ("agent\n".into(), "mine\n".into())
    );
    Ok(())
}
