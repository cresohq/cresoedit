//! Several windows of one client, and what is left when a client goes.

use std::path::PathBuf;

use creso_agents::chat_files::ChatFiles;
use creso_agents::hub::SessionCommand;
use creso_agents::{AgentEvent, LocalSessionId, ProviderId};
use creso_chats_client::protocol::{Answer, ChatAction, Command, Env, SendMode};

use super::client::{TestClient, TestResult};
use super::connections::{Stage, message};
use crate::agent_registry::{AgentRegistry, ChatFolders};
use crate::clients::{Clients, disconnect};
use crate::words::ChatError;

/// The projects whose chats the client reads.
fn reads(stage: &Stage, client: &TestClient) -> Vec<PathBuf> {
    stage.host.update(|cx| {
        let clients = &cx.global::<Clients>().list;
        clients
            .get(&client.id)
            .map_or_default(|client| client.reads.keys().cloned().collect())
    })
}

fn queued(client: &TestClient, stage: &Stage, chat_id: &str) -> Vec<u64> {
    client
        .chat(&stage.project, chat_id)
        .map_or_default(|chat| chat.prompt_queue.iter().map(|item| item.id).collect())
}

fn end_turn(stage: &Stage, local_id: LocalSessionId) -> TestResult {
    stage.say(AgentEvent::TurnCompleted {
        local_id,
        stop_reason: Some("end_turn".into()),
    })
}

fn sends_blocked(stage: &Stage, id: LocalSessionId) -> bool {
    stage.host.update(|cx| {
        let registry = cx.global::<AgentRegistry>();
        let runtime = registry.workspaces.get(&stage.project);
        runtime
            .and_then(|runtime| runtime.session(id))
            .is_none_or(crate::agent_panel::AgentSessionState::send_blocked)
    })
}

#[test]
fn a_chat_stays_read_until_the_last_window_of_its_project_closes() -> TestResult {
    let stage = Stage::new()?;
    let (_, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    let ask = |client: &TestClient, command| stage.host.update(|cx| client.ask(command, cx));
    for viewer in [1, 2] {
        let project = stage.project.clone();
        ask(&client, Command::OpenProject { project, viewer })?;
    }
    stage.exchange(&mut [&mut client])?;
    for (viewer, left) in [(1, vec![stage.project.clone()]), (2, Vec::new())] {
        let project = stage.project.clone();
        ask(&client, Command::CloseProject { project, viewer })?;
        assert_eq!(reads(&stage, &client), left, "window {viewer} closed");
    }
    assert!(client.chat(&stage.project, &chat_id).is_some());
    Ok(())
}

/// An overview shows the chats of a project that no window has open. Paired devices must not see
/// the project because of that.
#[test]
fn listed_projects_are_loaded_but_not_open() -> TestResult {
    let stage = Stage::new()?;
    let other = stage.project.join("other");
    std::fs::create_dir(&other)?;
    let (id, chat_id) = stage.working_in(&other)?;
    end_turn(&stage, id)?;
    let load_state = || {
        stage.host.update(|cx| {
            let registry = cx.global::<AgentRegistry>();
            let runtime = registry.workspaces.get(&other)?;
            Some((
                runtime.is_window_open(),
                runtime.listed_in_companion(cx.time()),
            ))
        })
    };
    let mut client = stage.connect()?;
    let list = |client: &TestClient, projects: &[&PathBuf], viewer| {
        let projects = projects.iter().map(|path| (*path).clone()).collect();
        stage
            .host
            .update(|cx| client.ask(Command::ListProjects { projects, viewer }, cx))
    };
    // The chat is saved and its project forgotten, as after a start of the program.
    stage
        .host
        .update(|cx| AgentRegistry::evict_if_unused(&other, cx));
    stage.exchange(&mut [&mut client])?;
    assert_eq!(load_state(), None);

    for viewer in [1, 2] {
        list(&client, &[&other], viewer)?;
    }
    stage.exchange(&mut [&mut client])?;
    assert_eq!(load_state(), Some((false, false)));
    assert!(client.chat(&other, &chat_id).is_some());

    // Each window lists for itself, and the last one that stops puts the chats away.
    list(&client, &[], 1)?;
    assert!(load_state().is_some(), "window 2 still lists it");
    list(&client, &[&stage.project], 2)?;
    stage.exchange(&mut [&mut client])?;
    assert_eq!(load_state(), None);

    // A program that is gone lists nothing.
    list(&client, &[&other], 1)?;
    assert!(load_state().is_some());
    stage.host.run_until_parked();
    stage.host.update(|cx| disconnect(client.id, cx));
    assert_eq!(load_state(), None);
    Ok(())
}

#[test]
fn every_window_holds_back_the_message_it_edits() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    for text in ["first", "second"] {
        stage.act(&mut client, &chat_id, message(text))?;
    }
    stage.exchange(&mut [&mut client])?;
    let waiting = queued(&client, &stage, &chat_id);
    let [first, second] = waiting.as_slice() else {
        return Err(format!("{waiting:?}").into());
    };
    let hold = |id, viewer| ChatAction::HoldQueued { id, viewer };
    stage.act(&mut client, &chat_id, hold(Some(*first), 1))?;
    stage.act(&mut client, &chat_id, hold(Some(*second), 2))?;
    stage.act(&mut client, &chat_id, hold(None, 2))?;
    end_turn(&stage, id)?;
    assert!(
        stage.agents.commands(id).is_empty(),
        "window 1 still edits the first message"
    );
    stage.act(&mut client, &chat_id, hold(None, 1))?;
    let sent = stage.agents.commands(id);
    assert!(
        matches!(sent.as_slice(), [SessionCommand::SendPrompt { prompt, .. }] if prompt == "first"),
        "{sent:?}"
    );
    Ok(())
}

#[test]
fn a_client_that_goes_leaves_no_chat_blocked_and_no_project_open() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    end_turn(&stage, id)?;
    let open = Command::OpenProject {
        project: stage.project.clone(),
        viewer: 9,
    };
    stage.host.update(|cx| client.ask(open, cx))?;
    stage.act(&mut client, &chat_id, ChatAction::BeginPaste { paste: 1 })?;
    stage.act(&mut client, &chat_id, ChatAction::BeginRewind)?;
    assert!(sends_blocked(&stage, id));
    let windows = |stage: &Stage| {
        stage.host.update(|cx| {
            let registry = cx.global::<AgentRegistry>();
            let runtime = registry.workspaces.get(&stage.project);
            runtime.map(|runtime| runtime.attached_windows.len())
        })
    };
    assert_eq!(windows(&stage), Some(2));
    stage.host.update(|cx| disconnect(client.id, cx));
    assert!(!sends_blocked(&stage, id));
    assert_eq!(windows(&stage), Some(1), "the window of the stage");
    Ok(())
}

#[test]
fn a_message_the_turn_does_not_take_waits_and_is_not_refused() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    stage.host.update(|cx| {
        cx.update_global::<AgentRegistry, _>(|registry, _| registry.hub.close_session(id));
    });
    let steer = ChatAction::Send {
        text: "also this".into(),
        attachments: Vec::new(),
        mode: SendMode::Steer,
        unasked: false,
    };
    stage.act(&mut client, &chat_id, steer)?;
    stage.exchange(&mut [&mut client])?;
    let chat = client.chat(&stage.project, &chat_id);
    assert!(chat.is_some_and(|chat| chat.last_error.is_some()));
    assert_eq!(queued(&client, &stage, &chat_id).len(), 1);
    Ok(())
}

#[test]
fn waiting_messages_are_saved_whenever_they_change() -> TestResult {
    let stage = Stage::new()?;
    let (_, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    for text in ["one", "two"] {
        stage.act(&mut client, &chat_id, message(text))?;
    }
    stage.exchange(&mut [&mut client])?;
    let waiting = queued(&client, &stage, &chat_id);
    let [first, second] = waiting.as_slice() else {
        return Err(format!("{waiting:?}").into());
    };
    let edit = ChatAction::EditQueued {
        id: *second,
        text: "changed".into(),
        attachments: Vec::new(),
    };
    let folder = ChatFolders::inside(&stage.project).chats;
    let file = ChatFiles::file_of(&folder, &stage.project, &chat_id);
    let steps = [
        (None, vec!["one", "two"]),
        (Some(edit), vec!["one", "changed"]),
        (
            Some(ChatAction::RemoveQueued { id: *first }),
            vec!["changed"],
        ),
        (Some(ChatAction::ClearQueue { keep: None }), vec![]),
    ];
    for (action, expected) in steps {
        let name = format!("{action:?}");
        if let Some(action) = action {
            stage.act(&mut client, &chat_id, action)?;
        }
        let saved = std::fs::read_to_string(&file)?;
        let body = saved.split_once('\n').map_or("{}", |(_, body)| body);
        let body: serde_json::Value = serde_json::from_str(body)?;
        let prompts = body.pointer("/queue/prompts");
        let prompts = prompts.and_then(|prompts| prompts.as_array());
        let texts = prompts.into_iter().flatten();
        let texts = texts.filter_map(|prompt| prompt.get("text")?.as_str());
        assert_eq!(texts.collect::<Vec<_>>(), expected, "{name}");
    }
    Ok(())
}

#[test]
fn what_cannot_be_done_is_not_answered_as_done() -> TestResult {
    let stage = Stage::new()?;
    let (_, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    let send = ChatAction::SendQueued {
        id: 77,
        reject_plan: true,
    };
    for action in [send, ChatAction::Steer { id: 77 }] {
        let name = format!("{action:?}");
        let answer = stage.act(&mut client, &chat_id, action)?;
        assert_eq!(answer, Some(Ok(Answer::Changed(false))), "{name}");
    }
    let watch = Command::WatchTurn {
        project: stage.project.clone(),
        chat_id: "gone".into(),
        own_limits: false,
    };
    let (_, answer) = stage.host.update(|cx| client.ask(watch, cx))?;
    assert_eq!(answer, Some(Err(ChatError::ChatNotOpen)));
    Ok(())
}

/// Whoever takes over an agent that went on must not wait for a turn that is over.
#[test]
fn a_turn_that_is_over_is_told_at_once() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let client = stage.connect()?;
    let ask = |command| stage.host.update(|cx| client.ask(command, cx));
    let watch = || Command::WatchTurn {
        project: stage.project.clone(),
        chat_id: chat_id.clone(),
        own_limits: true,
    };
    for provider in [ProviderId::Claude, ProviderId::Codex] {
        let go_on = Command::ContinueUnattended {
            project: stage.project.clone(),
            chat_id: chat_id.clone(),
            provider,
            profile_id: None,
            model: None,
            initial_config: None,
            prompt: "go on".into(),
            env: Env::default(),
        };
        let (_, answer) = ask(go_on)?;
        assert_eq!(answer, Some(Err(ChatError::RunChatBusy)), "{provider}");
    }
    assert_eq!(ask(watch())?.1, None, "it works");
    end_turn(&stage, id)?;
    let (_, answer) = ask(watch())?;
    assert!(
        matches!(&answer, Some(Ok(Answer::TurnEnded(end))) if end.ok),
        "{answer:?}"
    );
    Ok(())
}
