//! Commands about whole projects, and what agents ask about each other.

use creso_agents::AgentEvent;
use std::collections::BTreeMap;

use creso_agents::creso_mcp::delegation::DelegationRequest;
use creso_agents::creso_mcp::model::AgentStatus;
use creso_chats_client::protocol::{Answer, Command};
use creso_chats_client::remote::RemoteShadow;
use creso_core::FolderMove;

use super::client::{TestClient, TestResult};
use super::connections::{Stage, message};
use crate::words::ChatError;

type Heard = Result<Answer, ChatError>;

/// Asks for `command` and waits for the answer.
fn ask(stage: &Stage, client: &mut TestClient, command: Command) -> TestResult<Heard> {
    let (number, answer) = stage.host.update(|cx| client.ask(command, cx))?;
    if let Some(answer) = answer {
        return Ok(answer);
    }
    let heard = stage.exchange(&mut [client])?;
    let mut answers = heard.into_iter().flat_map(|applied| applied.replies);
    let (_, answer) = answers
        .find(|(answered, _)| *answered == number)
        .ok_or("no answer")?;
    Ok(answer)
}

#[test]
fn a_renamed_folder_takes_its_chats_along() -> TestResult {
    let stage = Stage::new()?;
    let old = stage.project.join("old");
    let new = stage.project.join("new");
    std::fs::create_dir(&old)?;
    let mut client = stage.connect()?;
    let load = |project: &std::path::Path| Command::Load {
        project: project.to_path_buf(),
        pinned: true,
    };
    assert_eq!(ask(&stage, &mut client, load(&old))?, Ok(Answer::Nothing));
    stage.exchange(&mut [&mut client])?;
    let (id, chat_id) = stage.working_in(&old)?;

    let unload = || Command::Unload {
        projects: vec![old.clone(), stage.project.join("never opened")],
    };
    let refused = ask(&stage, &mut client, unload())?;
    assert_eq!(refused, Err(ChatError::ProjectBusy));
    stage.exchange(&mut [&mut client])?;
    assert!(client.chat(&old, &chat_id).is_some(), "still open");

    stage.say(AgentEvent::TurnCompleted {
        local_id: id,
        stop_reason: Some("end_turn".into()),
    })?;
    let unloaded = ask(&stage, &mut client, unload())?;
    let expected = Answer::Unloaded {
        projects: vec![(old.clone(), true)],
        error: None,
    };
    assert_eq!(unloaded, Ok(expected));
    assert!(client.chat(&old, &chat_id).is_none());

    let begin = Command::BeginMove {
        projects: vec![FolderMove::new(old.clone(), new.clone())],
        folders: Vec::new(),
    };
    assert_eq!(ask(&stage, &mut client, begin)?, Ok(Answer::Nothing));
    std::fs::rename(&old, &new)?;
    let finished = ask(&stage, &mut client, Command::FinishMove)?;
    assert_eq!(finished, Ok(Answer::Nothing));
    assert_eq!(ask(&stage, &mut client, load(&new))?, Ok(Answer::Nothing));
    stage.exchange(&mut [&mut client])?;
    assert!(client.chat(&new, &chat_id).is_some());
    Ok(())
}

#[test]
fn agents_hear_of_each_other() -> TestResult {
    let stage = Stage::new()?;
    let (_, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    let Ok(Answer::Agents(agents)) = ask(&stage, &mut client, Command::Agents)? else {
        return Err("no list".into());
    };
    let [agent] = agents.as_slice() else {
        return Err(format!("not one agent: {agents:?}").into());
    };
    assert_eq!(
        (&agent.chat_id, agent.status),
        (&chat_id, AgentStatus::Working)
    );
    Ok(())
}

#[test]
fn an_agent_hears_why_it_cannot_delegate() -> TestResult {
    let stage = Stage::new()?;
    let (_, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    for request in [None, Some(DelegationRequest::Status(1))] {
        let command = Command::Delegate {
            project: stage.project.clone(),
            chat_id: chat_id.clone(),
            cwd: stage.project.clone(),
            request: request.clone(),
        };
        let answer = ask(&stage, &mut client, command)?;
        let Ok(Answer::Delegated(result)) = answer else {
            return Err(format!("{request:?}: {answer:?}").into());
        };
        let told = result.map_or_else(|error| error, |run| run.to_string());
        assert!(told.contains("turned off"), "{request:?}: {told}");
    }
    Ok(())
}

/// The texts the phones show, as they arrive at the program that serves them.
fn on_phones(
    stage: &Stage,
    client: &mut TestClient,
    shadow: &mut RemoteShadow,
) -> TestResult<Option<Vec<String>>> {
    let command = Command::RemoteState {
        git: BTreeMap::new(),
        has_phones: false,
        again: false,
    };
    let Ok(Answer::RemoteState(changes)) = ask(stage, client, command)? else {
        return Err("no state".into());
    };
    Ok(changes.map(|changes| {
        let snapshots = shadow.apply(*changes);
        let chats = snapshots.values().flat_map(|project| &project.active_chats);
        let messages = chats.flat_map(|chat| &chat.messages);
        messages.map(|message| message.text.clone()).collect()
    }))
}

#[test]
fn phones_get_only_what_changed() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    let mut shadow = RemoteShadow::default();
    let long = "word ".repeat(10_000);
    stage.text(id, &long)?;
    let texts = on_phones(&stage, &mut client, &mut shadow)?;
    assert_eq!(texts, Some(vec!["hi".into(), long.clone()]));
    assert_eq!(on_phones(&stage, &mut client, &mut shadow)?, None);

    stage.say(AgentEvent::TurnCompleted {
        local_id: id,
        stop_reason: Some("end_turn".into()),
    })?;
    assert!(on_phones(&stage, &mut client, &mut shadow)?.is_some());
    stage.act(&mut client, &chat_id, message("more"))?;
    let number = client.copy.request(Command::RemoteState {
        git: BTreeMap::new(),
        has_phones: false,
        again: false,
    })?;
    stage.host.update(|cx| client.speak(cx))?;
    let answer = stage.exchange(&mut [&mut client])?;
    let mut answers = answer.into_iter().flat_map(|applied| applied.replies);
    let Some((_, Ok(Answer::RemoteState(Some(changes))))) =
        answers.find(|(answered, _)| *answered == number)
    else {
        return Err("no change".into());
    };
    let size = serde_json::to_string(&changes)?.len();
    assert!(size < long.len(), "the transcript was sent again: {size}");
    let snapshots = shadow.apply(*changes);
    let mut chats = snapshots.values().flat_map(|project| &project.active_chats);
    let chat = chats.next().ok_or("no chat")?;
    let texts: Vec<_> = chat.messages.iter().map(|message| &*message.text).collect();
    assert_eq!(texts, ["hi", &long, "more"]);
    Ok(())
}

#[test]
fn a_rename_in_one_editor_leaves_the_other_alone() -> TestResult {
    let stage = Stage::new()?;
    let (old, new) = (stage.project.join("old"), stage.project.join("new"));
    std::fs::create_dir(&old)?;
    let (mut renames, mut shows) = (stage.connect()?, stage.connect()?);
    let project = || old.clone();
    let open = |viewer| Command::OpenProject {
        project: project(),
        viewer,
    };
    for client in [&mut renames, &mut shows] {
        assert_eq!(ask(&stage, client, open(1))?, Ok(Answer::Nothing));
    }
    stage.exchange(&mut [&mut renames, &mut shows])?;

    let unload = Command::Unload {
        projects: vec![project()],
    };
    assert!(ask(&stage, &mut renames, unload)?.is_ok());
    let begin = |to: &std::path::Path| Command::BeginMove {
        projects: vec![FolderMove::new(project(), to.to_path_buf())],
        folders: Vec::new(),
    };
    assert_eq!(ask(&stage, &mut renames, begin(&new))?, Ok(Answer::Nothing));
    // The note about the first rename has to stay until that one is over.
    let other = begin(&stage.project.join("other"));
    assert_eq!(
        ask(&stage, &mut shows, other)?,
        Err(ChatError::ProjectMoving)
    );
    let finish = || Command::FinishMove;
    assert_eq!(ask(&stage, &mut shows, finish())?, Ok(Answer::Nothing));
    let journal = stage.project.join("chats/moves.json");
    assert!(journal.exists());

    // It fails. The window of the other editor still shows the project.
    assert_eq!(ask(&stage, &mut renames, finish())?, Ok(Answer::Nothing));
    assert!(!journal.exists());
    let load = Command::Load {
        project: project(),
        pinned: false,
    };
    assert_eq!(ask(&stage, &mut renames, load)?, Ok(Answer::Nothing));
    let close = Command::CloseProject {
        project: project(),
        viewer: 1,
    };
    assert_eq!(ask(&stage, &mut renames, close)?, Ok(Answer::Nothing));
    stage.exchange(&mut [&mut renames, &mut shows])?;
    assert!(shows.copy.project(&old).is_some());
    Ok(())
}
