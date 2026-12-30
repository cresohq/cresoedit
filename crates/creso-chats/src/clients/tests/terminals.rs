//! A program in a terminal and an editor show the same chats.

use std::sync::Arc;

use creso_agents::hub::SessionCommand;
use creso_agents::{
    AgentEvent, AgentProfilesConfig, ApprovalMode, LocalSessionId, PermissionOption,
    PermissionOptionKind, PermissionRequest, ProviderId,
};
use creso_chats_client::protocol::{
    Answer, ChatAction, Command, EditorChange, EditorState, Env, OwnStart, SendMode, StartChat,
    ToLogic,
};

use super::client::{TestClient, TestResult};
use super::connections::{Stage, message};
use crate::clients::receive;

/// A client that says first that it is a terminal, with a variable of its shell.
fn terminal(stage: &Stage, value: &str) -> TestResult<TestClient> {
    let mut client = stage.host.update(|cx| TestClient::new(cx));
    let told = EditorState {
        environment: Env(vec![("SHELL_TELLS".into(), value.into())]),
        ..EditorState::default()
    };
    let told = EditorState::default().changes(&told);
    stage.host.update(|cx| {
        receive(client.id, ToLogic::Terminal(told), cx);
        let project = stage.project.clone();
        client.ask(Command::OpenProject { project, viewer: 1 }, cx)
    })?;
    stage.exchange(&mut [&mut client])?;
    Ok(client)
}

fn asks(local_id: LocalSessionId, request_id: &str) -> AgentEvent {
    let option = |id: &str, kind| PermissionOption {
        option_id: id.into(),
        label: id.into(),
        kind,
    };
    AgentEvent::PermissionRequested {
        local_id,
        request: PermissionRequest {
            request_id: request_id.into(),
            title: "Run make".into(),
            detail: String::new(),
            tool_name: None,
            file_path: None,
            crosses_sandbox_boundary: false,
            mcp_server: None,
            options: vec![
                option("always", PermissionOptionKind::AllowAlways),
                option("once", PermissionOptionKind::AllowOnce),
                option("no", PermissionOptionKind::RejectOnce),
            ],
            command: Some("make".into()),
        },
    }
}

fn unasked(text: &str) -> ChatAction {
    ChatAction::Send {
        text: text.into(),
        attachments: Vec::new(),
        mode: SendMode::Next,
        unasked: true,
    }
}

fn end_turn(stage: &Stage, local_id: LocalSessionId) -> TestResult {
    stage.say(AgentEvent::TurnCompleted {
        local_id,
        stop_reason: Some("end_turn".into()),
    })
}

/// How the agent was told to answer its questions.
fn answered(stage: &Stage, id: LocalSessionId) -> Vec<(String, String)> {
    let commands = stage.agents.commands(id).into_iter();
    commands
        .filter_map(|command| match command {
            SessionCommand::RespondPermission {
                request_id,
                option_id,
            } => Some((request_id, option_id)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_chat_of_a_terminal_belongs_to_the_project_and_runs_as_the_terminal_wants() -> TestResult {
    let stage = Stage::new()?;
    let mut editor = stage.connect()?;
    let mut client = terminal(&stage, "yes")?;
    let folder = stage.project.join("sub");
    std::fs::create_dir(&folder)?;
    let start = Command::Start {
        project: stage.project.clone(),
        chat: StartChat {
            own: OwnStart {
                folder: Some(folder.clone()),
                approval: Some(ApprovalMode::Auto),
                ..OwnStart::default()
            },
            ..StartChat::new(ProviderId::Claude)
        },
    };
    let (_, answer) = stage.host.update(|cx| client.ask(start, cx))?;
    let Some(Ok(Answer::Chat(chat_id))) = answer else {
        return Err(format!("{answer:?}").into());
    };
    stage.exchange(&mut [&mut editor, &mut client])?;
    let shown = editor.chat(&stage.project, &chat_id).ok_or("not shown")?;
    assert_eq!(shown.cwd, folder);
    assert_eq!(shown.approval, Some(ApprovalMode::Auto));
    let started = stage.agents.started();
    let id = *started.last().ok_or("no agent")?;
    let spec = stage.agents.spec(id).ok_or("no spec")?;
    assert_eq!((spec.cwd, spec.approval_mode), (folder, ApprovalMode::Auto));
    let told = ("SHELL_TELLS".to_owned(), "yes".to_owned());
    assert!(spec.extra_env.contains(&told), "{:?}", spec.extra_env);
    let project_mode = stage.host.update(|cx| {
        let profiles = cx.profiles().cloned().unwrap_or_default();
        profiles.approval_mode_for_workspace(&stage.project)
    });
    assert_eq!(project_mode, ApprovalMode::default(), "the project's stays");
    Ok(())
}

#[test]
fn an_unasked_message_allows_everything_and_only_until_the_next_one() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let mut editor = stage.connect()?;
    let mut client = terminal(&stage, "yes")?;
    // The question is there before the message that would not have asked.
    stage.say(asks(id, "first"))?;
    stage.act(&mut client, &chat_id, unasked("go"))?;
    assert_eq!(answered(&stage, id), []);
    stage.act(&mut client, &chat_id, message("careful"))?;
    let answer = ChatAction::AnswerPermission {
        request_id: "first".into(),
        option_id: "no".into(),
    };
    stage.act(&mut editor, &chat_id, answer)?;
    end_turn(&stage, id)?;
    stage.say(asks(id, "second"))?;
    stage.exchange(&mut [&mut editor, &mut client])?;
    let once = |request: &str| (request.to_owned(), "once".to_owned());
    let all = answered(&stage, id);
    assert!(all.contains(&once("second")), "{all:?}");
    for client in [&editor, &client] {
        let chat = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
        let allowed = chat.unasked.as_ref().ok_or("nobody sees it")?;
        assert_eq!(allowed.count, 1);
        assert!(chat.pending_permission.is_none());
    }
    end_turn(&stage, id)?;
    stage.say(asks(id, "third"))?;
    stage.exchange(&mut [&mut editor, &mut client])?;
    assert_eq!(answered(&stage, id), []);
    let chat = editor.chat(&stage.project, &chat_id).ok_or("no chat")?;
    assert!(chat.unasked.is_none() && chat.pending_permission.is_some());
    Ok(())
}

#[test]
fn closing_a_terminal_does_not_archive_a_chat_now_used_elsewhere() -> TestResult {
    let stage = Stage::new()?;
    let (_, chat_id) = stage.working()?;
    let mut client = terminal(&stage, "yes")?;
    // `/archive` moves it, letting go of a chat that was empty does not.
    for unused_only in [true, false] {
        let archive = Command::Archive {
            project: stage.project.clone(),
            chats: vec![chat_id.clone()],
            unused_only,
        };
        stage.host.update(|cx| client.ask(archive, cx))?;
        stage.exchange(&mut [&mut client])?;
        let is_open = client.chat(&stage.project, &chat_id).is_some();
        assert_eq!(is_open, unused_only);
    }
    Ok(())
}

#[test]
fn a_question_is_answered_once_and_is_gone_everywhere() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let mut editor = stage.connect()?;
    let mut client = terminal(&stage, "yes")?;
    stage.say(asks(id, "it"))?;
    stage.exchange(&mut [&mut editor, &mut client])?;
    let answer = |option: &str| ChatAction::AnswerPermission {
        request_id: "it".into(),
        option_id: option.into(),
    };
    // Both answer before they hear of each other.
    stage.act(&mut client, &chat_id, answer("once"))?;
    stage.act(&mut editor, &chat_id, answer("no"))?;
    assert_eq!(answered(&stage, id), [("it".into(), "once".into())]);
    stage.exchange(&mut [&mut editor, &mut client])?;
    for client in [&editor, &client] {
        let chat = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
        assert!(chat.pending_permission.is_none());
    }
    Ok(())
}

#[test]
fn the_own_mode_of_a_chat_is_saved_and_leaves_the_project_alone() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let mut client = terminal(&stage, "yes")?;
    let mode = ApprovalMode::AutoApprove;
    stage.say(asks(id, "pending"))?;
    stage.act(&mut client, &chat_id, ChatAction::OwnApproval { mode })?;
    stage.exchange(&mut [&mut client])?;
    let chat = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
    assert!(
        chat.pending_permission.is_some(),
        "changing mode does not answer"
    );
    let commands = stage.agents.commands(id);
    let is_told = commands
        .iter()
        .any(|command| matches!(command, SessionCommand::SetApprovalMode(told) if *told == mode));
    assert!(is_told, "{commands:?}");
    stage.host.update(|cx| {
        use crate::agent_registry::AgentRegistry;
        AgentRegistry::push_approval_mode(&stage.project, ApprovalMode::Ask, &*cx);
    });
    assert!(stage.agents.commands(id).is_empty(), "it keeps its own");
    let folder = crate::agent_registry::ChatFolders::inside(&stage.project).chats;
    let file = creso_agents::chat_files::ChatFiles::file_of(&folder, &stage.project, &chat_id);
    assert!(std::fs::read_to_string(file)?.contains("\"approval\""));
    Ok(())
}

#[test]
fn only_chats_that_say_something_were_used() -> TestResult {
    let stage = Stage::new()?;
    let (_, chat_id) = stage.working()?;
    let mut client = terminal(&stage, "yes")?;
    let project = stage.project.clone();
    let start = Command::Start {
        project: project.clone(),
        chat: StartChat::new(ProviderId::Claude),
    };
    stage.host.update(|cx| client.ask(start, cx))?;
    stage.exchange(&mut [&mut client])?;
    let ask = Command::LastUsed { project };
    let (_, answer) = stage.host.update(|cx| client.ask(ask, cx))?;
    let Some(Ok(Answer::Used(used))) = answer else {
        return Err(format!("{answer:?}").into());
    };
    assert!(
        matches!(used.as_slice(), [(id, at)] if *id == chat_id && *at > 0),
        "{used:?}"
    );
    Ok(())
}

#[test]
fn a_terminal_hears_that_an_editor_changed_the_mode_of_the_project() -> TestResult {
    let stage = Stage::new()?;
    let mut editor = stage.connect()?;
    let mut client = terminal(&stage, "yes")?;
    let mode = |client: &TestClient| client.copy.project(&stage.project).and_then(|p| p.approval);
    let mut profiles = AgentProfilesConfig::default();
    profiles.set_approval_mode_for_workspace(&stage.project, ApprovalMode::AutoApprove);
    let told = vec![EditorChange::Profiles(1, Some(Arc::new(profiles)))];
    stage
        .host
        .update(|cx| receive(editor.id, ToLogic::Editor(told), cx));
    stage.exchange(&mut [&mut editor, &mut client])?;
    assert_eq!(mode(&client), Some(ApprovalMode::AutoApprove));
    Ok(())
}
