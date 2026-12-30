//! A program on another computer: what it sees, what it may do, and what a lost connection costs.

mod harness;

use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_agents::hub::SessionCommand;
use creso_agents::{
    AgentEvent, ApprovalMode, ContextAttachment, PermissionOption, PermissionOptionKind,
    PermissionRequest,
};
use creso_chats_client::protocol::{
    Answer, Change, ChatAction, Command, Enters, ForEditor, FromComputer, ProjectChange,
    SignInCode, SpokenVersion, ToComputer, ToLogic,
};
use creso_remote::{
    ComputerCaller, EditorCall, EditorSays, PilotControl, RemoteCommand, RoutineAction,
    RoutineAnswer,
};

use super::super::tests::client::{TestClient, TestResult};
use super::super::tests::connections::message;
use super::COMES_BACK_WITHIN;
use crate::agent_registry::AgentRegistry;
use crate::clients;
use crate::phone::Phone;
use crate::words::ChatError;

use harness::{DEVICE, Host};

fn permission(local_id: u64) -> AgentEvent {
    let option = |id: &str, kind| PermissionOption {
        option_id: id.into(),
        label: id.into(),
        kind,
    };
    AgentEvent::PermissionRequested {
        local_id,
        request: PermissionRequest {
            request_id: "ask".into(),
            title: "Run a command".into(),
            detail: String::new(),
            tool_name: None,
            command: None,
            file_path: None,
            crosses_sandbox_boundary: false,
            mcp_server: None,
            options: vec![
                option("yes", PermissionOptionKind::AllowOnce),
                option("no", PermissionOptionKind::RejectOnce),
            ],
        },
    }
}

fn answer(option_id: &str) -> ChatAction {
    ChatAction::AnswerPermission {
        request_id: "ask".into(),
        option_id: option_id.into(),
    }
}

#[test]
fn a_computer_shows_a_chat_as_it_is_and_only_what_is_available() -> TestResult {
    let host = Host::new()?;
    let hidden = host.hidden_project()?;
    let (id, chat_id) = host.stage.working()?;
    let mut computer = host.connect("s")?;
    let project = host.stage.project.clone();
    let shown: Vec<_> = computer.copy.projects().map(|(path, _)| path).collect();
    assert_eq!(shown, [project.as_path()]);
    let about = computer.copy.computer().ok_or("nothing about it")?;
    let listed: Vec<_> = about.projects.iter().map(|listed| &listed.path).collect();
    assert_eq!(listed, [&project]);
    assert!(
        about.profiles.custom_binaries.is_empty(),
        "paths of this computer"
    );
    assert!(!about.editor_open);

    let read = Command::ReadChats {
        project: project.clone(),
        chats: vec![chat_id.clone()],
    };
    assert_eq!(host.ask(&mut computer, read)?, Ok(Answer::Nothing));
    host.stage.text(id, "Hello")?;
    host.exchange(&mut computer)?;
    let chat = computer.copy.project(&project).ok_or("no project")?;
    let chat = chat.chat_by_id(&chat_id).ok_or("no chat")?;
    assert_eq!(chat.messages.last().map(|m| m.text.as_str()), Some("Hello"));

    // A request made by hand reaches nothing else.
    let commands = [
        Command::ReadChats {
            project: hidden.clone(),
            chats: vec!["c".into()],
        },
        Command::Transcripts {
            project: hidden.clone(),
            chats: vec!["c".into()],
        },
        Command::OpenProject {
            project: hidden.clone(),
            viewer: 1,
        },
        Command::DeleteArchived {
            project: hidden.clone(),
            chats: vec!["c".into()],
        },
        Command::Chat {
            project: hidden.clone(),
            chat_id: "c".into(),
            action: ChatAction::Stop,
        },
        Command::ApprovalMode {
            project: hidden.clone(),
            mode: ApprovalMode::Ask,
        },
        Command::Pilot {
            project: hidden.clone(),
            action: PilotControl::Play,
        },
        Command::Routine {
            project: hidden.clone(),
            action: RoutineAction::NewForm,
        },
        Command::Transcripts {
            project: "/nowhere".into(),
            chats: Vec::new(),
        },
    ];
    for command in commands {
        let asked = format!("{command:?}");
        assert_eq!(
            host.ask(&mut computer, command)?,
            Err(ChatError::NotAvailable),
            "{asked}"
        );
    }

    // It becomes available, and is not any more.
    let pin = |pinned: &[PathBuf]| {
        let host = &host.stage.host;
        host.update(|cx| AgentRegistry::set_pinned_projects(pinned, cx));
    };
    pin(std::slice::from_ref(&hidden));
    host.exchange(&mut computer)?;
    assert!(computer.copy.project(&hidden).is_some());
    pin(&[]);
    host.exchange(&mut computer)?;
    assert!(computer.copy.project(&hidden).is_none());
    let about = computer.copy.computer().ok_or("nothing about it")?;
    assert_eq!(about.projects.len(), 1);
    Ok(())
}

#[test]
fn what_belongs_to_the_computer_itself_is_refused() -> TestResult {
    let host = Host::new()?;
    let (_, chat_id) = host.stage.working()?;
    let mut computer = host.connect("s")?;
    let project = host.stage.project.clone();
    let file = |path: &str| ContextAttachment {
        label: "file".into(),
        path: path.into(),
        line_range: None,
        snippet: None,
        image: None,
        prompt_skill: false,
        inline_range: None,
    };
    let attach = |path: &str| ChatAction::SetAttachments {
        attachments: vec![file(path)],
    };
    let steps_out = project.join("../secret");
    let steps_out = steps_out.to_str().ok_or("no text")?;
    let without_text = ContextAttachment {
        snippet: Some(String::new()),
        ..file("/etc/passwd")
    };
    let without_text = ChatAction::SetAttachments {
        attachments: vec![without_text],
    };
    let mut start = creso_chats_client::protocol::StartChat::new(creso_agents::ProviderId::Claude);
    start.own.folder = Some("/another-project".into());
    let bypass = ChatAction::Send {
        text: "do it".into(),
        mode: creso_chats_client::protocol::SendMode::Next,
        attachments: Vec::new(),
        unasked: true,
    };
    let commands = [
        Command::Start {
            project: project.clone(),
            chat: start,
        },
        host.chat(&chat_id, bypass),
        Command::StopWork,
        Command::KeyStored { stored: true },
        Command::SignInCode {
            provider: creso_agents::ProviderId::Claude,
            code: None::<SignInCode>,
        },
        Command::Unload {
            projects: vec![project.clone()],
        },
        Command::RecheckClis { folder: None },
        Command::ParkIdle { except: None },
        host.chat(&chat_id, ChatAction::FolderTrusted),
        host.chat(&chat_id, ChatAction::EndTarget),
        host.chat(&chat_id, attach("/etc/passwd")),
        host.chat(&chat_id, attach("../secret")),
        host.chat(&chat_id, attach(steps_out)),
        host.chat(&chat_id, without_text),
    ];
    for command in commands {
        let asked = format!("{command:?}");
        assert_eq!(
            host.ask(&mut computer, command)?,
            Err(ChatError::OnlyThere),
            "{asked}"
        );
    }
    let inside = project.join("src/main.rs");
    let inside = inside.to_str().ok_or("no text")?;
    let allowed = host.chat(&chat_id, attach(inside));
    assert_eq!(host.ask(&mut computer, allowed)?, Ok(Answer::Nothing));

    // One that claims to be an editor is no computer.
    computer.send(1000, &ToLogic::Editor(Vec::new()))?;
    host.stage.host.run_until_parked();
    assert!(computer.line.hears.is_closed());
    assert_eq!(host.guests(), 0);
    Ok(())
}

#[test]
fn a_request_is_answered_once_from_either_computer() -> TestResult {
    let host = Host::new()?;
    let (id, chat_id) = host.stage.working()?;
    let mut here = host.stage.connect()?;
    let mut computer = host.connect("s")?;
    host.stage.say(permission(id))?;
    host.exchange(&mut computer)?;
    let asked = computer
        .copy
        .project(&host.stage.project)
        .ok_or("no project")?;
    let asked = asked.chat_by_id(&chat_id).ok_or("no chat")?;
    assert!(asked.pending_permission.is_some());

    let first = host.ask(&mut computer, host.chat(&chat_id, answer("yes")))?;
    assert_eq!(first, Ok(Answer::Nothing));
    let second = host.stage.act(&mut here, &chat_id, answer("no"))?;
    assert_eq!(second, Some(Err(ChatError::AlreadyAnswered)));
    let third = host.ask(&mut computer, host.chat(&chat_id, answer("no")))?;
    assert_eq!(third, Err(ChatError::AlreadyAnswered));
    let given = host.stage.agents.commands(id);
    assert!(
        matches!(given.as_slice(), [SessionCommand::RespondPermission { option_id, .. }]
            if option_id == "yes"),
        "{given:?}"
    );
    Ok(())
}

#[test]
fn without_remote_approvals_a_computer_approves_nothing() -> TestResult {
    let host = Host::new()?;
    let (id, chat_id) = host.stage.working()?;
    host.editor(|settings| settings.remote.allow_approvals = false);
    let mut computer = host.connect("s")?;
    assert_eq!(
        computer.copy.computer().map(|about| about.allow_approvals),
        Some(false)
    );
    host.stage.say(permission(id))?;
    let project = host.stage.project.clone();
    let set = |option: &str, value: &str| ChatAction::SetOption {
        option_id: option.into(),
        value: value.into(),
        only_chat: false,
    };
    let plan = ChatAction::AnswerPlan {
        request_id: "plan".into(),
        accepted: true,
        reason: None,
    };
    let run = RoutineAction::Run {
        id: "r".into(),
        request_id: "1".into(),
    };
    let commands = [
        host.chat(&chat_id, answer("yes")),
        host.chat(&chat_id, plan),
        host.chat(&chat_id, set("mode", "bypassPermissions")),
        host.chat(
            &chat_id,
            ChatAction::OwnApproval {
                mode: ApprovalMode::AutoApprove,
            },
        ),
        Command::ApprovalMode {
            project: project.clone(),
            mode: ApprovalMode::AutoApprove,
        },
        Command::Routine {
            project: project.clone(),
            action: run,
        },
    ];
    for command in commands {
        let asked = format!("{command:?}");
        assert_eq!(
            host.ask(&mut computer, command)?,
            Err(ChatError::ApprovalsOff),
            "{asked}"
        );
    }
    assert!(
        host.stage.agents.commands(id).is_empty(),
        "nothing reached the agent"
    );
    // Fewer permissions are no approval.
    let less = Command::ApprovalMode {
        project,
        mode: ApprovalMode::Ask,
    };
    assert_eq!(host.ask(&mut computer, less)?, Ok(Answer::Nothing));
    Ok(())
}

#[test]
fn an_answer_goes_on_after_a_lost_connection() -> TestResult {
    let host = Host::new()?;
    let (id, chat_id) = host.stage.working()?;
    let mut computer = host.connect("s")?;
    let project = host.stage.project.clone();
    let read = Command::ReadChats {
        project: project.clone(),
        chats: vec![chat_id.clone()],
    };
    host.ask(&mut computer, read)??;
    host.stage.text(id, "One")?;
    host.exchange(&mut computer)?;
    host.stage.text(id, " two")?;
    computer.lose();
    for word in 0..200 {
        host.stage.text(id, &format!(" {word}"))?;
    }
    host.come_back(&mut computer)?;
    assert!(computer.welcome.heard.is_some(), "the session goes on");
    host.exchange(&mut computer)?;
    let chat = computer.copy.project(&project).ok_or("no project")?;
    let chat = chat.chat_by_id(&chat_id).ok_or("no chat")?;
    let text = chat
        .messages
        .last()
        .map_or_default(|message| message.text.clone());
    assert!(
        text.starts_with("One two 0 1") && text.ends_with(" 199"),
        "{text}"
    );
    Ok(())
}

/// How many messages wait behind the turn that runs.
fn queued(host: &Host, chat_id: &str) -> TestResult<usize> {
    let mut client: TestClient = host.stage.connect()?;
    host.stage.exchange(&mut [&mut client])?;
    let chat = client.chat(&host.stage.project, chat_id).ok_or("no chat")?;
    Ok(chat.prompt_queue.len())
}

#[test]
fn a_message_sent_while_the_connection_breaks_arrives_once() -> TestResult {
    // It arrived and only the answer is lost, or it got lost itself.
    for arrives in [true, false] {
        let host = Host::new()?;
        let (_, chat_id) = host.stage.working()?;
        let mut computer = host.connect("s")?;
        let number = computer
            .copy
            .request(host.chat(&chat_id, message("next")))?;
        if arrives {
            computer.speak()?;
            host.stage.host.run_until_parked();
        } else {
            computer.keep();
        }
        computer.lose();
        host.stage.host.run_until_parked();
        host.come_back(&mut computer)?;
        let applied = host.exchange(&mut computer)?;
        let replies = applied.iter().flat_map(|applied| &applied.replies);
        let replies: Vec<_> = replies.filter(|(request, _)| *request == number).collect();
        assert_eq!(
            replies,
            [&(number, Ok(Answer::Nothing))],
            "arrives: {arrives}"
        );
        assert_eq!(queued(&host, &chat_id)?, 1, "arrives: {arrives}");
    }
    Ok(())
}

#[test]
fn after_a_long_time_the_computer_hears_which_messages_arrived() -> TestResult {
    let host = Host::new()?;
    let (_, chat_id) = host.stage.working()?;
    let mut computer = host.connect("s")?;
    let sent = computer
        .copy
        .request(host.chat(&chat_id, message("next")))?;
    let refused = computer.copy.request(host.chat("gone", message("next")))?;
    computer.speak()?;
    host.stage.host.run_until_parked();
    computer.lose();
    host.stage.host.advance_clock(COMES_BACK_WITHIN / 2);
    assert_eq!(host.guests(), 1);
    host.stage.host.advance_clock(COMES_BACK_WITHIN);
    assert_eq!(host.guests(), 0, "nothing is kept for one that stays away");
    let never_sent = computer
        .copy
        .request(host.chat(&chat_id, message("later")))?;
    host.come_back(&mut computer)?;
    assert_eq!(computer.welcome.heard, None);
    assert_eq!(
        computer.welcome.done,
        [sent],
        "not {refused} and {never_sent}"
    );
    host.exchange(&mut computer)?;
    assert_eq!(queued(&host, &chat_id)?, 2);
    Ok(())
}

#[test]
fn different_versions_only_name_themselves() -> TestResult {
    let host = Host::new()?;
    let others = [
        r#"{"enter":{"protocol":0,"release":"4.7.0","session":"s","got":0,"unanswered":[]}}"#,
        r#"{"enter":{"protocol":99,"release":"9.0.0","anything":{"new":true}}}"#,
        r#"{"hello":"there"}"#,
        "no message",
    ];
    for first in others {
        let line = host.line(first)?;
        let answer = SpokenVersion::read(&line.hears.try_recv()?);
        assert_eq!(answer, Some(SpokenVersion::own()), "{first}");
        assert!(line.hears.is_closed(), "{first}");
        assert_eq!(host.guests(), 0, "{first}");
    }
    // One that says nothing does not stay either.
    let (says, incoming) = async_channel::unbounded();
    let (outgoing, hears) = async_channel::unbounded::<String>();
    let caller = ComputerCaller {
        device_id: DEVICE.into(),
        incoming,
        outgoing,
    };
    let command = RemoteCommand::OpenComputer(caller);
    host.stage.host.update(|cx| Phone::hear(command, cx));
    host.stage.host.advance_clock(Duration::from_secs(60));
    assert!(hears.is_closed() && says.is_closed());
    Ok(())
}

#[test]
fn a_computer_that_asks_but_does_not_read_fills_no_memory() -> TestResult {
    let host = Host::new()?;
    let enters = FromComputer::Enter(Enters {
        version: SpokenVersion::own(),
        session: "s".into(),
        got: 0,
        unanswered: Vec::new(),
    });
    let way = async_channel::bounded(1);
    let line = host.line_with(&serde_json::to_string(&enters)?, way)?;
    for n in 1..=50 {
        let says = ToLogic::Again(u64::MAX);
        let message = FromComputer::Says { n, says };
        line.says.try_send(serde_json::to_string(&message)?)?;
        host.stage.host.run_until_parked();
    }
    let mut heard = 0;
    while line.hears.try_recv().is_ok() {
        heard += 1;
        host.stage.host.run_until_parked();
    }
    assert!(heard < 15, "{heard}");
    assert!(line.hears.is_closed(), "it connects again");
    Ok(())
}

#[test]
fn a_revoked_computer_does_nothing_more() -> TestResult {
    let host = Host::new()?;
    let (_, chat_id) = host.stage.working()?;
    let mut computer = host.connect("s")?;
    // The message is on its way when the pairing ends.
    computer
        .copy
        .request(host.chat(&chat_id, message("next")))?;
    computer.speak()?;
    assert!(host.bridge.revoke_device(DEVICE)?);
    host.stage.host.run_until_parked();
    assert!(computer.line.hears.is_closed());
    assert_eq!(host.guests(), 0);
    assert_eq!(queued(&host, &chat_id)?, 0);
    assert!(
        host.enter(&computer.copy, "s").is_err(),
        "it does not come back"
    );
    Ok(())
}

#[test]
fn an_editor_there_runs_creso_pilot_and_routines() -> TestResult {
    let host = Host::new()?;
    let project = host.stage.project.clone();
    let mut computer = host.connect("s")?;
    let play = || Command::Pilot {
        project: project.clone(),
        action: PilotControl::Play,
    };
    assert_eq!(
        host.ask(&mut computer, play())?,
        Err(ChatError::NeedsEditor)
    );

    let editor = host.editor(|_| {});
    host.exchange(&mut computer)?;
    assert_eq!(
        computer.copy.computer().map(|about| about.editor_open),
        Some(true)
    );
    assert_eq!(host.ask(&mut computer, play())?, Ok(Answer::Nothing));
    let action = RoutineAction::Delete { id: "r".into() };
    let number = computer.copy.request(Command::Routine {
        project: project.clone(),
        action,
    })?;
    host.exchange(&mut computer)?;
    let mut asked = host.stage.host.take_for_editors().into_iter();
    let calls: Vec<_> = asked
        .by_ref()
        .filter_map(|(_, told)| match told {
            ForEditor::Phone { number, call } => Some((number, call)),
            _ => None,
        })
        .collect();
    let [
        (_, EditorCall::Pilot { .. }),
        (call, EditorCall::Routine { .. }),
    ] = &*calls
    else {
        return Err(format!("{calls:?}").into());
    };
    let says = EditorSays::Routine(Ok(RoutineAnswer::Done));
    let says = ToLogic::Phone {
        number: *call,
        says,
    };
    host.stage
        .host
        .update(|cx| clients::receive(editor, says, cx));
    let applied = host.exchange(&mut computer)?;
    let mut replies = applied.into_iter().flat_map(|applied| applied.replies);
    let done = replies.find(|(request, _)| *request == number);
    assert_eq!(
        done,
        Some((number, Ok(Answer::Routine(Ok(RoutineAnswer::Done)))))
    );
    Ok(())
}

#[test]
fn nothing_private_goes_to_a_computer() -> TestResult {
    let host = Host::new()?;
    host.bridge.start_pairing()?;
    let first = FromComputer::Enter(Enters {
        version: SpokenVersion::own(),
        session: "s".into(),
        got: 0,
        unanswered: Vec::new(),
    });
    let line = host.line(&serde_json::to_string(&first)?)?;
    let project = host.stage.project.clone();
    host.stage
        .host
        .update(|cx| cx.tell_select(Path::new(&project), "chat"));
    host.stage.host.run_until_parked();
    let mut batches = Vec::new();
    while let Ok(message) = line.hears.try_recv() {
        if let ToComputer::Changes(batch) = serde_json::from_str(&message)? {
            batches.push(batch);
        }
    }
    let changes: Vec<_> = batches
        .into_iter()
        .flat_map(|batch| batch.changes)
        .collect();
    assert!(!changes.is_empty());
    for change in changes {
        let private = matches!(
            &change,
            Change::Phone(_)
                | Change::NewVersion(_)
                | Change::Project {
                    change: ProjectChange::Select(_),
                    ..
                }
        );
        assert!(!private, "{change:?}");
    }
    Ok(())
}
