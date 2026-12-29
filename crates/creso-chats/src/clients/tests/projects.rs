//! Commands about whole projects, and what agents ask about each other.

use creso_agents::AgentEvent;
use creso_agents::creso_mcp::delegation::DelegationRequest;
use creso_agents::creso_mcp::model::AgentStatus;
use creso_chats_client::protocol::{Answer, Command};
use creso_core::FolderMove;

use super::client::{TestClient, TestResult};
use super::connections::Stage;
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
        let told = result.map_or_else(|error| error, |run| run["error"].to_string());
        assert!(told.contains("turned off"), "{request:?}: {told}");
    }
    Ok(())
}
