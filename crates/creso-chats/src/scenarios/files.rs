//! Saving, loading, archiving, and rewinding.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use creso_agents::{
    AgentEvent, AgentRunState, ChatMessageRole, CodexCheckpoint, MAX_CHAT_TITLE_CHARS, ProviderId,
    RewindPlan, WorkspaceChatStore,
};
use creso_chats_client::store::StoreProblem;
use creso_remote::RemoteCommand;
use serde_json::json;

use super::{
    AgentRegistry, Stage, TestResult, connected, files_in, finished, prompts, saved_chats,
    store_files, text,
};

#[test]
fn a_chat_comes_back_after_a_restart_and_resumes() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    let title = stage.chat(id, |chat| chat.title.clone())?;
    let stage = stage.restart();
    let id = stage.only_chat()?;
    assert_eq!(stage.texts(id)?, ["first", "done"]);
    assert_eq!(stage.chat(id, |chat| chat.title.clone())?, title);
    assert_eq!(stage.state(id)?, AgentRunState::Idle);
    assert!(
        stage.agents.started().is_empty(),
        "nothing starts on its own"
    );

    let live = stage.run(|cx| AgentRegistry::ensure_session_connected(&stage.project, id, cx));
    let spec = stage.agents.spec(live).ok_or("not started")?;
    assert_eq!(spec.resume_remote_id.as_deref(), Some("remote-1"));
    Ok(())
}

#[test]
fn a_title_from_the_phone_stays_after_a_restart_and_when_the_agent_names_the_chat() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Codex)?;
    let workspace_id = stage
        .registry(|registry| Some(registry.workspace(&stage.project)?.workspace_id.clone()))
        .ok_or("no project")?;
    let rename = RemoteCommand::RenameChat {
        workspace_id,
        chat_id: stage.chat(id, |chat| chat.chat_id.clone())?,
        title: format!(" {} ", "é".repeat(MAX_CHAT_TITLE_CHARS + 1)),
    };
    stage.run(|cx| AgentRegistry::handle_remote_command(rename, cx));
    let chosen = "é".repeat(MAX_CHAT_TITLE_CHARS);
    assert_eq!(stage.chat(id, |chat| chat.title.clone())?, chosen);

    let stage = stage.restart();
    let id = stage.only_chat()?;
    let live = stage.run(|cx| AgentRegistry::ensure_session_connected(&stage.project, id, cx));
    stage.say(connected(live))?;
    let remote_session_id = stage
        .chat(live, |chat| chat.remote_session_id.clone())?
        .ok_or("not connected")?;
    stage.say(AgentEvent::TitleUpdated {
        local_id: live,
        remote_session_id,
        title: "Automatic".into(),
    })?;
    assert_eq!(stage.chat(live, |chat| chat.title.clone())?, chosen);
    Ok(())
}

#[test]
fn a_queue_that_was_running_goes_on_after_a_restart() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.enqueue(id, "two")?;
    let stage = stage.restart();
    let live = stage.only_chat()?;
    assert_eq!(stage.agents.started(), [live]);
    stage.say(connected(live))?;
    assert_eq!(prompts(&stage.agents.commands(live)), ["two"]);
    Ok(())
}

#[test]
fn chats_of_a_missing_folder_stay_and_their_work_waits() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    stage.enqueue(id, "two")?;
    let planned = stage.idle(ProviderId::Codex)?;
    let soon = stage.wall_time();
    stage.edit(planned, |chat| {
        chat.scheduled_prompts
            .enqueue("planned".into(), Vec::new(), soon);
    })?;
    let unplugged = stage.folder.path().join("unplugged");
    std::fs::rename(&stage.project, &unplugged)?;

    // Started, used, and closed twice without the folder.
    let mut stage = stage.restart();
    for _ in 0..2 {
        assert_eq!(saved_chats(&stage).chats.len(), 2);
        stage.pass(Duration::from_secs(60));
        assert!(stage.agents.started().is_empty(), "nothing can run there");
        let chats = stage.registry(|registry| {
            let project = registry.workspace(&stage.project);
            project.map(|project| {
                project
                    .sessions
                    .iter()
                    .map(|c| c.local_id)
                    .collect::<Vec<_>>()
            })
        });
        for id in chats.ok_or("no project")? {
            stage.run(|cx| AgentRegistry::persist_live_session(&stage.project, id, cx));
        }
        stage = stage.restart();
    }
    assert_eq!(saved_chats(&stage).chats.len(), 2);

    std::fs::rename(&unplugged, &stage.project)?;
    stage.pass(Duration::from_secs(31));
    let mut sent = Vec::new();
    for live in stage.agents.started() {
        stage.say(connected(live))?;
        let commands = stage.agents.commands(live);
        sent.extend(prompts(&commands).into_iter().map(ToOwned::to_owned));
    }
    sent.sort();
    assert_eq!(sent, ["planned", "two"]);
    Ok(())
}

#[test]
fn a_running_reply_is_saved_now_and_then() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.working(ProviderId::Claude, "one")?;
    let saved = || {
        let chats = saved_chats(&stage).chats;
        let texts = chats.first().map(|chat| {
            let messages = chat.messages.iter();
            messages
                .map(|message| message.text.clone())
                .collect::<Vec<_>>()
        });
        texts.unwrap_or_default()
    };
    // The first words of the reply show that the agent has the message, which is saved. The ones
    // right after them do not save again.
    stage.say(text(id, "ha"))?;
    stage.say(text(id, "lf"))?;
    assert_eq!(saved(), ["one", "ha"]);
    stage.say(finished(id))?;
    assert_eq!(saved(), ["one", "half"]);
    Ok(())
}

#[test]
fn a_closed_project_leaves_memory_and_its_chats_stay_on_disk() -> TestResult {
    let stage = Stage::new()?;
    stage.idle(ProviderId::Claude)?;
    let loaded = || stage.registry(|registry| registry.workspace(&stage.project).is_some());
    stage.close_window();
    assert!(!loaded());
    assert_eq!(saved_chats(&stage).chats.len(), 1);
    let files = store_files(&stage)?;
    stage.open_window();
    assert!(loaded());
    assert_eq!(stage.texts(stage.only_chat()?)?, ["first", "done"]);
    assert_eq!(store_files(&stage)?, files, "loading changes nothing");
    Ok(())
}

#[test]
fn an_archived_chat_is_restored_once_its_agent_is_ready() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    let chat_id = stage.chat(id, |chat| chat.chat_id.clone())?;
    let archived = stage.run(|cx| AgentRegistry::archive_session(&stage.project, id, cx));
    assert!(archived.is_some());
    stage.settle();
    let store = saved_chats(&stage);
    assert_eq!((store.chats.len(), store.archived.len()), (0, 1));

    let results = Rc::new(RefCell::new(Vec::new()));
    let restore = || {
        let results = Rc::clone(&results);
        stage.run(|cx| {
            AgentRegistry::restore_archived_chat(&stage.project, &chat_id, cx, move |result, _| {
                results.borrow_mut().push(result.is_ok());
            });
        });
        stage.settle();
    };
    restore();
    let live = stage
        .agents
        .started()
        .last()
        .copied()
        .ok_or("not started")?;
    let spec = stage.agents.spec(live).ok_or("not started")?;
    assert_eq!(spec.resume_remote_id, Some(format!("remote-{id}")));
    assert!(stage.only_chat().is_err());

    // Its agent fails: the chat stays in the archive, and can be restored again.
    stage.say(AgentEvent::Exited {
        local_id: live,
        exit_code: Some(1),
    })?;
    assert_eq!(*results.borrow(), [false]);
    assert!(stage.only_chat().is_err());
    restore();
    let live = stage
        .agents
        .started()
        .last()
        .copied()
        .ok_or("not started")?;
    stage.say(connected(live))?;
    assert_eq!(*results.borrow(), [false, true]);
    assert_eq!(stage.texts(live)?, ["first", "done"]);
    let stage = stage.restart();
    assert_eq!(saved_chats(&stage).archived.len(), 0);
    assert_eq!(stage.texts(stage.only_chat()?)?, ["first", "done"]);
    Ok(())
}

#[test]
fn a_deleted_chat_is_gone_for_good() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    let chat_id = stage.chat(id, |chat| chat.chat_id.clone())?;
    let deleted = stage.run(|cx| {
        AgentRegistry::archive_session(&stage.project, id, cx);
        AgentRegistry::delete_archived_chat(&stage.project, &chat_id, cx)
    });
    assert!(deleted);
    let stage = stage.restart();
    assert!(stage.only_chat().is_err());
    assert_eq!(saved_chats(&stage).archived.len(), 0);
    Ok(())
}

#[test]
fn a_lost_session_starts_fresh_and_says_so() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Claude)?;
    stage.pass(Duration::from_secs(7));
    let live = stage.run(|cx| AgentRegistry::ensure_session_connected(&stage.project, id, cx));
    let mut event = connected(live);
    if let AgentEvent::Connected { resume_failed, .. } = &mut event {
        *resume_failed = Some(format!("remote-{id}"));
    }
    stage.say(event)?;
    let (previous, handoff) = stage.chat(live, |chat| {
        let previous = chat.previous_remote_session_id.clone();
        (previous, chat.needs_history_handoff)
    })?;
    assert_eq!(previous, Some(format!("remote-{id}")));
    assert!(handoff, "the new session gets the conversation");
    let last = stage.transcript(live)?.pop();
    assert!(last.is_some_and(|(role, text)| role == ChatMessageRole::System && !text.is_empty()));
    Ok(())
}

#[test]
fn a_rewind_goes_to_the_agent_and_shortens_the_chat() -> TestResult {
    let stage = Stage::new()?;
    let id = stage.idle(ProviderId::Codex)?;
    let thread = format!("remote-{id}");
    let checkpoint: CodexCheckpoint = serde_json::from_value(json!({
        "thread_id": thread, "turn_id": "turn", "changes": [], "untracked_tools": false,
    }))?;
    let plan = RewindPlan::preview(
        &stage.project,
        &[checkpoint],
        &std::collections::BTreeSet::new(),
    )?;
    stage.edit(id, |chat| chat.rewinding = true)?;
    let reply = stage.run(|cx| AgentRegistry::rewind_session(id, plan, cx))?;
    let mut commands = stage.agents.commands(id);
    let Some(creso_agents::hub::SessionCommand::Rewind { plan, result }) = commands.pop() else {
        return Err(format!("no rewind: {commands:?}").into());
    };
    result.try_send(Ok(plan))?;
    assert!(reply.try_recv()?.is_ok());
    let first = stage.chat(id, |chat| chat.messages.first().map(|message| message.id))?;
    let left = stage.run(|cx| AgentRegistry::finish_rewind(&stage.project, id, first, cx));
    assert_eq!(left, Some(0));
    assert!(!stage.chat(id, |chat| chat.rewinding)?);
    Ok(())
}

/// Chats 4.6.0 saved for a project at `/work/example`: queued and planned messages, a plan, a
/// target, an archived chat, and one of a provider this version does not know.
const SAVED_BY_4_6: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../creso-chats/src/scenarios/chats-4.6.0"
);

/// Copies the files of `from` to `to`. Files of a project start with the hash of its path.
fn copy_store(from: &Path, to: &Path, hash: &str) -> TestResult {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let target = to.join(name.replace("8aeec79346099dba", hash));
        if entry.path().is_dir() {
            copy_store(&entry.path(), &target, hash)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[test]
fn chats_saved_by_4_6_are_taken_over_and_stay_as_they_were() -> TestResult {
    let stage = Stage::new()?;
    let earlier = stage.folders().earlier;
    let active = WorkspaceChatStore::store_path_for(&earlier, &stage.project);
    let hash = active.file_stem().ok_or("no name")?.to_string_lossy();
    copy_store(Path::new(SAVED_BY_4_6), &earlier, &hash)?;
    let before = files_in(&earlier)?;

    let stage = stage.restart();
    let shown = |stage: &Stage| {
        let mut shown = stage.registry(|registry| {
            let project = registry.workspace(&stage.project);
            project.map_or_else(Vec::new, |project| {
                let chats = project.sessions.iter();
                chats
                    .map(|chat| (chat.title.clone(), chat.messages.len()))
                    .collect()
            })
        });
        shown.sort();
        shown
    };
    let expected = [("#2", 2), ("Plan it", 2), ("Rename the parser", 3)];
    let expected = expected.map(|(title, count)| (title.to_owned(), count));
    assert_eq!(shown(&stage), expected);
    let [archived] = saved_chats(&stage)
        .archived
        .try_into()
        .map_err(|_| "not one")?;
    assert_eq!(archived.messages.len(), 2);
    let problems = stage.registry(|registry| {
        let project = registry.workspace(&stage.project);
        project.map(|project| project.saved.problems().to_vec())
    });
    let [StoreProblem::Newer { .. }] = problems.as_deref().unwrap_or_default() else {
        return Err(format!("the chat of an unknown provider: {problems:?}").into());
    };

    let stage = stage.restart();
    assert_eq!(shown(&stage), expected, "nothing comes twice");
    assert_eq!(files_in(&earlier)?, before, "the old folder is only read");
    Ok(())
}
