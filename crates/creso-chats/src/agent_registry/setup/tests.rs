//! The way of a proposal, with an editor and an agent played by the test.

use std::cell::RefCell;
use std::error::Error;
use std::path::PathBuf;
use std::rc::Rc;

use creso_agents::creso_mcp::ToolAccess;
use creso_agents::hub::{ScriptedAgents, SessionCommand};
use creso_agents::{AgentEvent, AgentHub, AgentProfilesConfig, ProviderId};
use creso_chats_client::protocol::{Command, EditorChange, ForEditor, ToLogic};
use creso_remote::{ChatDetailDto, RemoteCommand, Reply, SetupChangeDto, WorkspaceOverviewDto};
use serde_json::json;

use super::*;
use crate::agent_panel::state::setup::ChatSetup;
use crate::agent_registry::going_on::WorkKind;
use crate::agent_registry::snapshot::{SwitchContext, build_workspace_snapshot};
use crate::agent_registry::{ChatFolders, ChatStart};
use crate::clients;
use crate::testing::TestHost;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;
type Heard = Rc<RefCell<Option<Outcome>>>;

/// How long a call of the agent in these tests waits.
const WAIT: Duration = answer_within(ProviderId::Claude);

/// A project with an agent that works, and an editor that shows it.
struct Desk {
    host: TestHost,
    agents: ScriptedAgents,
    project: PathBuf,
    chat: LocalSessionId,
    editor: ClientId,
    _folder: tempfile::TempDir,
}

/// A question to an editor.
struct Asked {
    editor: ClientId,
    number: u64,
    id: String,
    ask: SetupQuestion,
}

impl Desk {
    fn new() -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        let project = creso_core::canonicalize_project_path(folder.path()).join("project");
        std::fs::create_dir(&project)?;
        let mut profiles = AgentProfilesConfig::default();
        // Never started: only a path that counts as an installed CLI.
        let binary = std::env::current_exe()?;
        profiles.custom_binaries.insert(ProviderId::Claude, binary);
        let host = TestHost::with_profiles(Some(profiles));
        let (hub, agents) = AgentHub::scripted();
        let folders = ChatFolders::inside(folder.path());
        host.update(|cx| AgentRegistry::init_with(hub, folders, &[], cx));
        let editor = open_editor(&host, &project);
        host.run_until_parked();
        let created = host.update(|cx| {
            let (start, prompt) = (ChatStart::default(), Some("set it up"));
            let provider = ProviderId::Claude;
            AgentRegistry::create_chat(&project, provider, None, start, prompt, None, cx)
        });
        host.run_until_parked();
        let chat = created.map_err(|err| format!("{err:?}"))?.local_id;
        agents.send(connected(chat))?;
        host.run_until_parked();
        host.take_for_editors();
        Ok(Self {
            host,
            agents,
            project,
            chat,
            editor,
            _folder: folder,
        })
    }

    fn session<R>(&self, read: impl FnOnce(&mut AgentSessionState) -> R) -> TestResult<R> {
        self.host
            .update(|cx| AgentRegistry::with_session_mut(&self.project, self.chat, cx, read))
            .ok_or_else(|| "no chat".into())
    }

    /// The agent proposes two changes, the second one an MCP server.
    fn propose(&self) -> TestResult<Heard> {
        let caller = CallerIdentity {
            chat_id: self.session(|chat| chat.chat_id.clone())?,
            project_root: self.project.clone(),
            cwd: self.project.clone(),
            access: ToolAccess::default(),
        };
        let heard = Heard::default();
        let given = Rc::clone(&heard);
        let arguments = json!({ "changes": [{}, {}] });
        self.host.update(|cx| {
            let answer = move |outcome| *given.borrow_mut() = Some(outcome);
            AgentRegistry::propose_setup(caller, arguments, answer, cx);
        });
        self.host.run_until_parked();
        Ok(heard)
    }

    /// The only question the editors got.
    fn asked(&self) -> TestResult<Asked> {
        self.host.run_until_parked();
        let mut asked = self.host.take_for_editors().into_iter().filter_map(|told| {
            let (editor, ForEditor::Ask { number, question }) = told else {
                return None;
            };
            match question {
                Question::Setup { id, ask } => Some(Asked {
                    editor,
                    number,
                    id,
                    ask,
                }),
                _ => None,
            }
        });
        match (asked.next(), asked.next()) {
            (Some(asked), None) => Ok(asked),
            (None, _) => Err("the editor was not asked".into()),
            (Some(first), Some(second)) => {
                Err(format!("asked twice: {:?}, {:?}", first.ask, second.ask).into())
            }
        }
    }

    fn answer(&self, asked: &Asked, answer: SetupAnswer) {
        let answer = ToLogic::Answer {
            number: asked.number,
            answer: EditorAnswer::Setup(answer),
        };
        self.host
            .update(|cx| clients::receive(asked.editor, answer, cx));
        self.host.run_until_parked();
    }

    /// The editor shows the proposal and waits for the user. Returns the question about that.
    fn show(&self) -> TestResult<Asked> {
        let show = self.asked()?;
        if !matches!(show.ask, SetupQuestion::Show { .. }) {
            return Err(format!("not shown: {:?}", show.ask).into());
        }
        self.answer(&show, SetupAnswer::Shown(Arc::new(proposal(&show.id))));
        let decision = self.asked()?;
        assert_eq!(decision.ask, SetupQuestion::Decision);
        Ok(decision)
    }

    /// The user answers, and the editor applies the changes.
    fn decide(&self, decision: &Asked) -> TestResult {
        self.answer(decision, SetupAnswer::Decided);
        let result = self.asked()?;
        assert_eq!(result.ask, SetupQuestion::Result);
        self.answer(&result, SetupAnswer::Result(Ok(String::from("applied 1"))));
        Ok(())
    }

    fn phone(&self, id: &str, checked: Option<Vec<usize>>) -> TestResult<Said> {
        let (reply, said) = Reply::new();
        let command = RemoteCommand::RespondSetup {
            workspace_id: creso_remote::workspace_id_for_path(&self.project),
            chat_id: self.session(|chat| chat.chat_id.clone())?,
            answer: RespondSetupRequest {
                request_id: id.to_owned(),
                accepted: checked.is_some(),
                checked: checked.unwrap_or_default(),
            },
            reply: Some(reply),
        };
        self.host
            .update(|cx| AgentRegistry::handle_remote_command(command, cx));
        self.host.run_until_parked();
        Ok(said)
    }

    /// What phones see.
    fn seen(&self) -> TestResult<(WorkspaceOverviewDto, ChatDetailDto)> {
        let snapshot = self.host.update(|cx| {
            let profiles = AgentProfilesConfig::default();
            let context = SwitchContext {
                profiles: &profiles,
                cli_statuses: &std::collections::BTreeMap::new(),
                api_key_stored: None,
                now: cx.time(),
            };
            cx.update_global::<AgentRegistry, _>(|registry, _| {
                let runtime = registry.workspaces.get_mut(&self.project)?;
                Some(build_workspace_snapshot(runtime, context, None))
            })
        });
        let mut snapshot = snapshot.ok_or("no project")?;
        let chat = snapshot.active_chats.pop().ok_or("no chat")?;
        Ok((snapshot.overview.ok_or("no overview")?, chat))
    }

    /// The request phones see, in every place that shows it.
    fn seen_request(&self) -> TestResult<Option<String>> {
        let (project, chat) = self.seen()?;
        let request = chat.pending_setup.map(|setup| setup.request_id.clone());
        assert_eq!(chat.summary.has_pending_setup, request.is_some());
        assert_eq!(project.setup_count, usize::from(request.is_some()));
        assert_eq!(project.approval_count, 0, "older apps do not count it");
        Ok(request)
    }

    fn end_turn(&self) -> TestResult {
        self.agents.send(AgentEvent::TurnCompleted {
            local_id: self.chat,
            stop_reason: Some(String::from("end_turn")),
        })?;
        self.host.run_until_parked();
        Ok(())
    }

    /// Sends `prompt` and returns what the agent got.
    fn send(&self, prompt: &str) -> TestResult<String> {
        drop(self.agents.commands(self.chat));
        self.session(|chat| chat.prompt_queue.enqueue(prompt.to_owned(), Vec::new()))?;
        self.host
            .update(|cx| AgentRegistry::resume_queue(&self.project, self.chat, cx));
        self.host.run_until_parked();
        let commands = self.agents.commands(self.chat);
        let sent = commands.into_iter().find_map(|command| match command {
            SessionCommand::SendPrompt { prompt, .. } => Some(prompt),
            _ => None,
        });
        sent.ok_or_else(|| "nothing was sent".into())
    }
}

type Said = async_channel::Receiver<Result<(), String>>;

fn open_editor(host: &TestHost, project: &Path) -> ClientId {
    host.update(|cx| {
        let editor = clients::connect(cx);
        let windowless = EditorChange::Windowless(false);
        clients::receive(editor, ToLogic::Editor(vec![windowless]), cx);
        let command = Command::OpenProject {
            project: project.to_path_buf(),
            viewer: 1,
        };
        let open = ToLogic::Request { number: 1, command };
        clients::receive(editor, open, cx);
        editor
    })
}

fn connected(local_id: LocalSessionId) -> AgentEvent {
    AgentEvent::Connected {
        local_id,
        remote_session_id: format!("remote-{local_id}"),
        models: Vec::new(),
        config_options: Vec::new(),
        account_label: None,
        supports_images: true,
        supports_steering: true,
        resume_failed: None,
    }
}

fn proposal(id: &str) -> SetupProposalDto {
    let change = |area: &str, on_computer: bool| SetupChangeDto {
        area: area.to_owned(),
        title: String::from("font_size"),
        old: Some(String::from("13")),
        new: String::from("15"),
        note: None,
        checked: !on_computer,
        on_computer,
    };
    SetupProposalDto {
        request_id: id.to_owned(),
        reason: Some(String::from("Larger text")),
        changes: vec![change("Setting", false), change("MCP server", true)],
    }
}

fn text(heard: &Heard) -> Option<String> {
    heard.borrow().clone().map(|outcome| match outcome {
        Ok(text) => format!("ok: {text}"),
        Err(text) => format!("error: {text}"),
    })
}

#[test]
fn the_first_answer_counts_and_every_phone_sees_that() -> TestResult {
    let desk = Desk::new()?;
    assert_eq!(desk.seen_request()?, None);
    let heard = desk.propose()?;
    let decision = desk.show()?;
    assert_eq!(desk.seen_request()?.as_ref(), Some(&decision.id));
    let kind = desk.host.update(|cx| {
        let registry = cx.global::<AgentRegistry>();
        assert_eq!(registry.open_questions().len(), 1);
        registry.working_chats(cx.time()).into_values().next()
    });
    assert_eq!(kind.map(|(kind, _)| kind), Some(WorkKind::Question));
    // One at a time.
    let second = desk.propose()?;
    assert_eq!(text(&second), Some(format!("error: {ALREADY}")));

    let first = desk.phone(&decision.id, Some(vec![0]))?;
    let passed_on = desk.asked()?;
    assert_eq!(passed_on.id, decision.id);
    assert_eq!(passed_on.ask, SetupQuestion::Answer(Some(vec![0])));
    assert!(first.try_recv().is_err(), "the editor decides");
    desk.answer(&passed_on, SetupAnswer::Taken(Ok(())));
    assert_eq!(first.try_recv()?, Ok(()));
    desk.answer(&decision, SetupAnswer::Decided);
    // The changes are still being applied, but nobody can answer any more.
    assert_eq!(desk.seen_request()?, None);
    assert_eq!(desk.seen()?.1.setup_answered.as_ref(), Some(&decision.id));
    let again = desk.phone(&decision.id, None)?;
    let refused = Err(ChatError::AlreadyAnswered.text());
    assert_eq!(again.try_recv()?, refused);
    assert_eq!(text(&heard), None);

    let result = desk.asked()?;
    desk.answer(&result, SetupAnswer::Result(Ok(String::from("applied 1"))));
    assert_eq!(text(&heard).as_deref(), Some("ok: applied 1"));
    desk.end_turn()?;
    assert_eq!(desk.send("go on")?, "go on", "the agent heard it already");

    // The computer was faster: the phone hears it.
    desk.propose()?;
    let decision = desk.show()?;
    let late = desk.phone(&decision.id, Some(vec![0]))?;
    let passed_on = desk.asked()?;
    desk.answer(
        &passed_on,
        SetupAnswer::Taken(Err(ChatError::AlreadyAnswered)),
    );
    assert_eq!(late.try_recv()?, refused);
    Ok(())
}

#[test]
fn a_late_answer_reaches_the_agent_with_the_next_message() -> TestResult {
    let desk = Desk::new()?;
    let heard = desk.propose()?;
    let decision = desk.show()?;
    desk.host
        .advance_clock(WAIT.saturating_sub(Duration::from_secs(1)));
    assert_eq!(text(&heard), None);
    desk.host.advance_clock(Duration::from_secs(1));
    assert_eq!(text(&heard), Some(format!("ok: {STILL_OPEN}")));
    desk.end_turn()?;
    assert_eq!(desk.seen_request()?.as_ref(), Some(&decision.id));
    // If the program ended now, the agent would hear that nothing comes any more.
    let saved = desk.session(|chat| chat.to_stored_chat(false).setup_result)?;
    assert!(saved.is_some_and(|saved| saved.contains("Nothing was applied")));

    // It stays open while the chat goes on.
    assert_eq!(desk.send("something else")?, "something else");
    desk.end_turn()?;
    desk.host.update(|cx| {
        AgentRegistry::evict_if_unused(&desk.project, cx);
    });
    desk.decide(&decision)?;
    let saved = desk.session(|chat| chat.to_stored_chat(false).setup_result)?;
    assert_eq!(saved.as_deref(), Some("applied 1"));

    assert_eq!(desk.send("/compact")?, "/compact", "commands stay in front");
    desk.end_turn()?;
    let sent = desk.send("next")?;
    assert!(
        sent.contains("applied 1") && sent.ends_with("\n\nnext"),
        "{sent}"
    );
    let shown = desk.session(|chat| chat.messages.last().map(|last| last.text.clone()))?;
    assert_eq!(shown.as_deref(), Some("next"), "the chat shows the message");
    desk.end_turn()?;
    assert_eq!(desk.send("once more")?, "once more", "told once");
    Ok(())
}

/// The agent gave up on its call, for example because the user sent something else at once.
#[test]
fn a_result_after_the_turn_comes_with_the_next_message() -> TestResult {
    let desk = Desk::new()?;
    desk.propose()?;
    let decision = desk.show()?;
    desk.end_turn()?;
    desk.decide(&decision)?;
    let sent = desk.send("next")?;
    assert!(sent.contains("applied 1"), "{sent}");
    Ok(())
}

/// A message the user sends at once ends the turn, but the chat goes on.
#[test]
fn a_message_that_goes_first_leaves_the_proposal_open() -> TestResult {
    let desk = Desk::new()?;
    desk.propose()?;
    let decision = desk.show()?;
    desk.host
        .update(|cx| AgentRegistry::interrupt_turn(&desk.project, desk.chat, cx))?;
    assert!(desk.asked().is_err(), "the dialog stays");
    desk.end_turn()?;
    assert_eq!(desk.seen_request()?.as_ref(), Some(&decision.id));
    Ok(())
}

#[test]
fn a_steered_message_takes_the_result_along_once() -> TestResult {
    let desk = Desk::new()?;
    desk.session(|chat| {
        let setup = &mut chat.setup;
        *setup = ChatSetup::restored(Some("applied 1".to_owned()));
        assert!(
            setup
                .wire_steer(1, "go on".to_owned())
                .contains("applied 1")
        );
        assert_eq!(setup.wire_steer(2, "and on".to_owned()), "and on");
        setup.steer_finished(2, true);
        setup.steer_finished(1, false);
        assert!(
            setup
                .wire_steer(3, "again".to_owned())
                .contains("applied 1")
        );
        setup.steer_finished(3, true);
        assert_eq!(setup.saved(), None);
    })
}

#[test]
fn a_proposal_outlives_its_window() -> TestResult {
    let desk = Desk::new()?;
    let heard = desk.propose()?;
    let first = desk.show()?;
    // Another window is there.
    desk.answer(&first, SetupAnswer::Gone);
    let second = desk.show()?;
    assert_ne!(second.id, first.id);
    let old = desk.phone(&first.id, Some(vec![0]))?;
    assert_eq!(old.try_recv()?, Err(ChatError::AlreadyAnswered.text()));

    // The editor closes: phones go on seeing the proposal, but nobody can apply it.
    desk.host.update(|cx| clients::disconnect(desk.editor, cx));
    desk.host.run_until_parked();
    assert_eq!(desk.seen_request()?.as_ref(), Some(&second.id));
    let refused = desk.phone(&second.id, Some(vec![0]))?;
    assert_eq!(refused.try_recv()?, Err(ChatError::SetupNeedsEditor.text()));
    assert_eq!(text(&heard), None);

    // The next one that opens shows it again.
    let editor = open_editor(&desk.host, &desk.project);
    let third = desk.show()?;
    assert_eq!(third.editor, editor);
    assert_eq!(desk.seen_request()?.as_ref(), Some(&third.id));

    desk.host.update(|cx| clients::disconnect(editor, cx));
    desk.host.run_until_parked();
    let rejected = desk.phone(&third.id, None)?;
    assert_eq!(rejected.try_recv()?, Ok(()));
    let result = text(&heard).unwrap_or_default();
    assert!(result.contains(r#""rejected":2"#), "{result}");
    assert_eq!(desk.seen_request()?, None);
    assert_eq!(desk.seen()?.1.setup_answered.as_ref(), Some(&third.id));
    Ok(())
}

#[test]
fn without_a_window_the_agent_hears_it_at_once() -> TestResult {
    let desk = Desk::new()?;
    let refused = desk.propose()?;
    desk.answer(&desk.asked()?, SetupAnswer::Refused(String::from("no")));
    assert_eq!(text(&refused).as_deref(), Some("error: no"));
    let nowhere = desk.propose()?;
    desk.answer(&desk.asked()?, SetupAnswer::NoWindow);
    assert_eq!(text(&nowhere), Some(format!("error: {NO_WINDOW}")));
    desk.host.update(|cx| clients::disconnect(desk.editor, cx));
    let closed = desk.propose()?;
    assert_eq!(text(&closed), Some(format!("error: {NO_EDITOR}")));
    Ok(())
}

/// How a chat ends.
type Way<'a> = &'a dyn Fn(&Desk);

#[test]
fn a_stopped_or_closed_chat_takes_its_proposal_back() -> TestResult {
    let stop = |desk: &Desk| {
        desk.host.update(|cx| {
            // Whether the agent could be reached does not matter here.
            drop(AgentRegistry::cancel_turn(&desk.project, desk.chat, cx));
        });
    };
    let close = |desk: &Desk| {
        desk.host
            .update(|cx| AgentRegistry::archive_session(&desk.project, desk.chat, cx));
    };
    let ways: [(&str, Way<'_>); 2] = [("stopped", &stop), ("closed", &close)];
    for (name, end) in ways {
        for user_was_faster in [false, true] {
            let desk = Desk::new()?;
            let heard = desk.propose()?;
            let decision = desk.show()?;
            end(&desk);
            let taken_back = desk.asked()?;
            assert_eq!(taken_back.ask, SetupQuestion::Close, "{name}");
            if user_was_faster {
                desk.decide(&decision)?;
                assert_eq!(text(&heard).as_deref(), Some("ok: applied 1"), "{name}");
            } else {
                desk.answer(&decision, SetupAnswer::Closed);
                assert_eq!(text(&heard), Some(format!("error: {STOPPED}")), "{name}");
            }
        }
    }
    Ok(())
}
