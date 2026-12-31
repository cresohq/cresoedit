use std::cell::Cell;
use std::error::Error;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use async_channel::Receiver;
use creso_agents::ProviderId;
use creso_chats_client::protocol::{EditorAnswer, EditorChange, ForEditor, Question, ToLogic};
use creso_remote::{
    EditorCall, EditorSays, FindFilesError, PhoneSays, PilotStatusDto, PromptMentions,
    ReadAloudCaller, ReadAloudFrame, Reply, RoutineAction, RoutineAnswer, RoutineError,
    WorkspaceSnapshot,
};

use super::*;
use crate::agent_panel::state::AgentSessionState;
use crate::clients;
use crate::testing::TestHost;

type TestResult = Result<(), Box<dyn Error>>;

const PROJECT: &str = "/nonexistent/creso-phone";

/// A chat manager with one chat, and with a server in name only.
struct Manager {
    host: TestHost,
    bridge: RemoteBridge,
    _folder: tempfile::TempDir,
}

fn manager() -> Result<Manager, Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let bridge = RemoteBridge::new(folder.path().join("devices.json"), true);
    let host = TestHost::new();
    host.update(|cx| {
        AgentRegistry::init(cx);
        Phone::init(cx);
        cx.update_global::<AgentRegistry, _>(|registry, _| {
            let chat = AgentSessionState::new(
                1,
                "chat".into(),
                PROJECT.into(),
                ProviderId::Codex,
                None,
                None,
                "New chat".into(),
            );
            let project = registry.ensure_workspace_mut(Path::new(PROJECT), true);
            project.sessions.push(chat);
        });
        Phone::use_bridge(&bridge, cx);
    });
    Ok(Manager {
        host,
        bridge,
        _folder: folder,
    })
}

impl Manager {
    fn editor(&self, about: Vec<EditorChange>) -> ClientId {
        self.host.update(|cx| {
            let editor = clients::connect(cx);
            clients::receive(editor, ToLogic::Editor(about), cx);
            editor
        })
    }

    fn command(&self, command: RemoteCommand) {
        self.host.update(|cx| calls::run(command, cx));
        self.host.run_until_parked();
    }

    fn calls(&self) -> Vec<(ClientId, u64, EditorCall)> {
        let told = self.host.take_for_editors().into_iter();
        told.filter_map(|(editor, told)| match told {
            ForEditor::Phone { number, call } => Some((editor, number, call)),
            _ => None,
        })
        .collect()
    }

    fn says(&self, editor: ClientId, number: u64, says: EditorSays) {
        let says = ToLogic::Phone { number, says };
        self.host.update(|cx| clients::receive(editor, says, cx));
    }
}

fn routine() -> (RemoteCommand, Receiver<Result<RoutineAnswer, RoutineError>>) {
    let (reply, answer) = Reply::new();
    let command = RemoteCommand::Routine {
        workspace_id: workspace_id_for_path(Path::new(PROJECT)),
        action: RoutineAction::NewForm,
        reply,
    };
    (command, answer)
}

#[test]
fn an_editor_answers_for_its_routines_and_without_one_the_phone_hears_no_at_once() -> TestResult {
    let manager = manager()?;
    let (command, answer) = routine();
    manager.command(command);
    assert_eq!(answer.try_recv()?, Err(RoutineError::Off));

    let editor = manager.editor(Vec::new());
    let other = manager.editor(Vec::new());
    let (command, answer) = routine();
    manager.command(command);
    let calls = manager.calls();
    let [(asked, number, EditorCall::Routine { .. })] = &*calls else {
        return Err(format!("{calls:?}").into());
    };
    assert_eq!(*asked, other, "no window shows it, so the newest one");
    let saved = || EditorSays::Routine(Ok(RoutineAnswer::Saved { id: "r".into() }));
    manager.says(editor, *number, saved());
    assert!(answer.is_empty(), "another editor was asked");
    manager.says(other, *number, saved());
    assert_eq!(
        answer.try_recv()?,
        Ok(RoutineAnswer::Saved { id: "r".into() })
    );

    // One that closes before it answers.
    let (command, answer) = routine();
    manager.command(command);
    manager.host.update(|cx| clients::disconnect(other, cx));
    assert_eq!(answer.try_recv()?, Err(RoutineError::Off));
    Ok(())
}

#[test]
fn only_an_editor_that_shows_the_project_finds_its_files() -> TestResult {
    let manager = manager()?;
    let find = || {
        let (reply, answer) = Reply::new();
        manager.command(RemoteCommand::FindFiles {
            workspace_id: workspace_id_for_path(Path::new(PROJECT)),
            query: "main".into(),
            reply,
        });
        answer
    };
    let shows = manager.editor(Vec::new());
    manager.editor(Vec::new());
    assert_eq!(find().try_recv()?, Err(FindFilesError::NotOpen));

    let open = ToLogic::Request {
        number: 1,
        command: creso_chats_client::protocol::Command::OpenProject {
            project: PROJECT.into(),
            viewer: 1,
        },
    };
    manager.host.update(|cx| clients::receive(shows, open, cx));
    let answer = find();
    let calls = manager.calls();
    let [(asked, number, EditorCall::FindFiles { query, .. })] = &*calls else {
        return Err(format!("{calls:?}").into());
    };
    assert_eq!((*asked, &**query), (shows, "main"));
    manager.says(shows, *number, EditorSays::Files(Ok(Vec::new())));
    assert_eq!(answer.try_recv()?, Ok(Vec::new()));
    assert!((manager.host).update(|cx| cx.global::<Phone>().calls.is_empty()));
    Ok(())
}

#[test]
fn an_editor_hears_when_the_phone_stops_listening() -> TestResult {
    let manager = manager()?;
    let editor = manager.editor(Vec::new());
    let (outgoing, phone) = async_channel::unbounded();
    manager.command(RemoteCommand::ReadAloud(ReadAloudCaller {
        text: "Done.".into(),
        from: 0,
        outgoing,
    }));
    let calls = manager.calls();
    let [(_, number, _)] = &*calls else {
        return Err(format!("{calls:?}").into());
    };
    manager.says(
        editor,
        *number,
        EditorSays::Sound(creso_remote::Pcm(vec![7])),
    );
    assert_eq!(phone.try_recv()?, ReadAloudFrame::Sound(vec![7]));
    drop(phone);
    manager.host.run_until_parked();
    let told = manager.host.take_for_editors();
    assert!(
        matches!(
            &*told,
            [(
                _,
                ForEditor::PhoneSays {
                    says: PhoneSays::End,
                    ..
                }
            )]
        ),
        "{told:?}"
    );
    assert!(
        manager
            .host
            .update(|cx| cx.global::<Phone>().calls.is_empty())
    );
    Ok(())
}

#[test]
fn an_editor_that_goes_on_reading_hears_that_the_phone_is_gone() -> TestResult {
    let manager = manager()?;
    let editor = manager.editor(Vec::new());
    let (outgoing, phone) = async_channel::unbounded();
    manager.command(RemoteCommand::ReadAloud(ReadAloudCaller {
        text: "Done.".into(),
        from: 0,
        outgoing,
    }));
    let calls = manager.calls();
    let [(_, number, _)] = &*calls else {
        return Err(format!("{calls:?}").into());
    };
    // The editor speaks before it is noticed otherwise.
    drop(phone);
    let sound = EditorSays::Sound(creso_remote::Pcm(vec![7]));
    manager.says(editor, *number, sound);
    manager.host.run_until_parked();
    let told = manager.host.take_for_editors();
    let ends = told.iter().filter(|(to, told)| {
        let end = matches!(told, ForEditor::PhoneSays { number: about, says: PhoneSays::End } if about == number);
        *to == editor && end
    });
    assert_eq!(ends.count(), 1, "{told:?}");
    Ok(())
}

fn pilot(state: &str) -> Result<Arc<PilotStatusDto>, serde_json::Error> {
    let pilot = serde_json::json!({
        "state": state, "state_label": "Working", "current": null, "retry_at": null,
        "queue": [], "results": [], "manual_tests": [],
    });
    serde_json::from_value(pilot).map(Arc::new)
}

#[test]
fn of_two_editors_one_speaks_for_a_project() -> TestResult {
    let manager = manager()?;
    let id = workspace_id_for_path(Path::new(PROJECT));
    let shown = [(id.clone(), WorkspaceSnapshot::default())].into();
    manager.bridge.sync_workspaces(shown);
    let state = || manager.bridge.pilot_status(&id).map(|pilot| pilot.state);
    let asked = || {
        manager.command(RemoteCommand::PilotControl {
            workspace_id: id.clone(),
            action: creso_remote::PilotControl::Pause,
        });
        manager.calls().first().map(|(editor, ..)| *editor)
    };
    let tells = |state| -> Result<_, Box<dyn Error>> {
        Ok(vec![EditorChange::Pilot(
            PROJECT.into(),
            Some(pilot(state)?),
        )])
    };
    let works = manager.editor(tells("running")?);
    let idle = manager.editor(tells("idle")?);
    assert_eq!(state(), Some(creso_remote::PilotRunState::Running));
    assert_eq!(asked(), Some(works));

    // None works: the one that shows the project.
    let stopped = ToLogic::Editor(tells("idle")?);
    manager
        .host
        .update(|cx| clients::receive(works, stopped, cx));
    assert_eq!(asked(), Some(idle), "the newest one");
    let open = ToLogic::Request {
        number: 1,
        command: creso_chats_client::protocol::Command::OpenProject {
            project: PROJECT.into(),
            viewer: 1,
        },
    };
    manager.host.update(|cx| clients::receive(works, open, cx));
    assert_eq!(asked(), Some(works));
    Ok(())
}

#[test]
fn creso_pilot_and_routines_show_only_while_their_editor_is_open() -> TestResult {
    let manager = manager()?;
    let id = workspace_id_for_path(Path::new(PROJECT));
    let shown = [(id.clone(), WorkspaceSnapshot::default())].into();
    manager.bridge.sync_workspaces(shown);
    let views = || {
        let pilot = manager.bridge.pilot_status(&id);
        (pilot.is_some(), manager.bridge.routines(&id).is_some())
    };
    assert_eq!(views(), (false, false));
    assert!(!manager.bridge.is_editor_open());
    let editor = manager.editor(vec![
        EditorChange::Pilot(PROJECT.into(), Some(pilot("running")?)),
        EditorChange::Routines(PROJECT.into(), Some(Arc::default())),
    ]);
    assert_eq!(views(), (true, true));
    assert!(manager.bridge.is_editor_open());
    // Turned off in the editor.
    let off = ToLogic::Editor(vec![EditorChange::Routines(PROJECT.into(), None)]);
    manager.host.update(|cx| clients::receive(editor, off, cx));
    assert_eq!(views(), (true, false));
    manager.host.update(|cx| clients::disconnect(editor, cx));
    assert_eq!(views(), (false, false));
    assert!(!manager.bridge.is_editor_open());
    Ok(())
}

#[test]
fn a_message_that_arrives_at_the_end_waits_for_the_next_manager() -> TestResult {
    let manager = manager()?;
    manager.bridge.remember_prompts(vec!["sent-1".into()]);
    manager.bridge.send_command(RemoteCommand::SendPrompt {
        workspace_id: workspace_id_for_path(Path::new(PROJECT)),
        chat_id: "chat".into(),
        prompt: " last words ".into(),
        images: Vec::new(),
        mentions: PromptMentions::default(),
        reply: None,
    })?;
    let sent = manager.host.update(Phone::finish);
    assert_eq!(sent, ["sent-1"]);
    let queued = manager.host.update(|cx| {
        let project = cx.global::<AgentRegistry>().workspace(Path::new(PROJECT));
        let chat = project.and_then(|project| project.session_by_chat_id("chat"));
        chat.map(|chat| {
            let mut queue = chat.prompt_queue.clone();
            queue.pop_next().map(|prompt| prompt.text)
        })
    });
    assert_eq!(queued, Some(Some(String::from("last words"))));

    // The next one takes over what was sent.
    let next = self::manager()?;
    next.host.update(|cx| {
        cx.global_mut::<Phone>().bridge = None;
        Phone::sent_before(sent, cx);
        Phone::use_bridge(&next.bridge, cx);
    });
    assert_eq!(next.bridge.sent_prompts(), ["sent-1"]);
    Ok(())
}

#[test]
fn a_phone_is_not_told_about_a_chat_the_user_looks_at() -> TestResult {
    let manager = manager()?;
    let editors = [manager.editor(Vec::new()), manager.editor(Vec::new())];
    for editor in editors {
        let command = creso_chats_client::protocol::Command::OpenProject {
            project: PROJECT.into(),
            viewer: 1,
        };
        let open = ToLogic::Request { number: 1, command };
        manager.host.update(|cx| clients::receive(editor, open, cx));
    }
    // An editor that shows something else is not asked.
    manager.editor(Vec::new());
    manager.host.take_for_editors();
    for (answers, expected) in [
        ([Some(false), Some(true)], true),
        ([Some(false), Some(false)], false),
        ([None, Some(true)], true),
        ([None, Some(false)], false),
    ] {
        let result = Rc::new(Cell::new(None));
        let tell = Rc::clone(&result);
        let task = manager.host.update(|cx| {
            cx.spawn(async move |cx| {
                tell.set(Some(is_watched(PROJECT.into(), "chat".into(), cx).await));
            })
        });
        manager.host.run_until_parked();
        let asked = manager.host.take_for_editors();
        assert_eq!(asked.len(), 2, "{asked:?}");
        for ((editor, asked), answer) in asked.into_iter().zip(answers) {
            let ForEditor::Ask { number, question } = asked else {
                return Err("not a question".into());
            };
            assert!(matches!(question, Question::Watched { chat_id, .. } if chat_id == "chat"));
            if let Some(watched) = answer {
                let answer = EditorAnswer::Watched(watched);
                let answer = ToLogic::Answer { number, answer };
                manager
                    .host
                    .update(|cx| clients::receive(editor, answer, cx));
            }
        }
        manager.host.run_until_parked();
        if answers == [None, Some(false)] {
            assert_eq!(result.get(), None, "one may still answer");
            manager.host.advance_clock(EDITOR_ANSWERS);
        }
        assert_eq!(result.get(), Some(expected), "{answers:?}");
        drop(task);
    }
    Ok(())
}
