//! What happens between the logic and its clients: two of them, a lost change, a slow one.

use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_agents::hub::{ScriptedAgents, SessionCommand};
use creso_agents::{
    AgentEvent, AgentHub, AgentProfilesConfig, AgentRunState, LocalSessionId, PermissionOption,
    PermissionOptionKind, PermissionRequest, ProviderId,
};
use creso_chats_client::clock::Clock;
use creso_chats_client::copy::{Applied, News};
use creso_chats_client::protocol::{
    Answer, BATCHES_AHEAD, Batch, Change, ChatAction, ChatChange, Command, HoldsUp, OPEN_REQUESTS,
    SendMode, StartChat, ToLogic,
};

use super::client::{TestClient, TestResult};
use crate::agent_registry::AgentRegistry;
use crate::clients::{Clients, commands, disconnect, receive};
use crate::context::Cx;
use crate::testing::TestHost;
use crate::words::ChatError;

/// A program with one open project and its agents.
pub(crate) struct Stage {
    pub(crate) host: TestHost,
    pub(crate) agents: ScriptedAgents,
    pub(crate) project: PathBuf,
    _folder: tempfile::TempDir,
}

impl Stage {
    pub(crate) fn new() -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        let project = crate::agent_registry::normalize_workspace_path(folder.path());
        let mut profiles = AgentProfilesConfig::default();
        let binary = std::env::current_exe()?;
        profiles.custom_binaries.insert(ProviderId::Claude, binary);
        let host = TestHost::with_profiles(Some(profiles));
        let (hub, agents) = AgentHub::scripted();
        let store = crate::agent_registry::ChatFolders::inside(folder.path());
        host.update(|cx| AgentRegistry::init_with(hub, store, &[], cx));
        host.update(|cx| AgentRegistry::attach_window(&project, 1, cx));
        host.run_until_parked();
        Ok(Self {
            host,
            agents,
            project,
            _folder: folder,
        })
    }

    pub(crate) fn connect(&self) -> TestResult<TestClient> {
        let mut client = self.host.update(|cx| TestClient::new(cx));
        self.exchange(&mut [&mut client])?;
        Ok(client)
    }

    pub(crate) fn batches(&self, client: &TestClient) -> Vec<Batch> {
        self.host.run_until_parked();
        let batches = self.host.take_delivered().into_iter();
        batches
            .filter(|(id, _)| *id == client.id)
            .map(|(_, batch)| batch)
            .collect()
    }

    /// Carries everything between the logic and `clients` until all are silent.
    pub(crate) fn exchange(&self, clients: &mut [&mut TestClient]) -> TestResult<Vec<Applied>> {
        let mut all = Vec::new();
        loop {
            self.host.run_until_parked();
            let batches = self.host.take_delivered();
            if batches.is_empty() {
                break;
            }
            for (id, batch) in batches {
                for client in clients.iter_mut().filter(|client| client.id == id) {
                    all.push(client.hear(&batch)?);
                    self.host.update(|cx| {
                        client.speak(cx)?;
                        client.read_all(cx)
                    })?;
                }
            }
        }
        for client in clients {
            self.host.update(|cx| client.check(cx))?;
        }
        Ok(all)
    }

    /// Starts a chat whose agent answers a message.
    pub(crate) fn working(&self) -> TestResult<(LocalSessionId, String)> {
        self.working_in(&self.project)
    }

    /// Starts such a chat in `project`.
    pub(crate) fn working_in(&self, project: &Path) -> TestResult<(LocalSessionId, String)> {
        let created = self.host.update(|cx| {
            let start = crate::agent_registry::ChatStart::default();
            let provider = ProviderId::Claude;
            AgentRegistry::create_chat(project, provider, None, start, Some("hi"), None, cx)
        })?;
        self.say(AgentEvent::Connected {
            local_id: created.local_id,
            remote_session_id: "remote".into(),
            models: Vec::new(),
            config_options: Vec::new(),
            account_label: None,
            supports_images: true,
            supports_steering: true,
            resume_failed: None,
        })?;
        let _ = self.agents.commands(created.local_id);
        Ok((created.local_id, created.chat_id))
    }

    pub(crate) fn say(&self, event: AgentEvent) -> TestResult {
        self.agents.send(event)?;
        self.host.run_until_parked();
        Ok(())
    }

    pub(crate) fn text(&self, local_id: LocalSessionId, delta: &str) -> TestResult {
        self.say(AgentEvent::TextDelta {
            local_id,
            delta: delta.into(),
        })
    }

    pub(crate) fn act(
        &self,
        client: &mut TestClient,
        chat_id: &str,
        action: ChatAction,
    ) -> TestResult<Option<Result<Answer, ChatError>>> {
        let answer = self.host.update(|cx| {
            let (_, answer) = client.act(&self.project, chat_id, action, cx)?;
            TestResult::Ok(answer)
        })?;
        // A message goes to the agent once it is saved.
        self.host.run_until_parked();
        Ok(answer)
    }
}

pub(crate) fn message(text: &str) -> ChatAction {
    ChatAction::Send {
        text: text.into(),
        attachments: Vec::new(),
        mode: SendMode::Next,
        unasked: false,
    }
}

fn title(client: &TestClient, stage: &Stage, chat_id: &str) -> Option<String> {
    Some(client.chat(&stage.project, chat_id)?.title.clone())
}

fn last_text(client: &TestClient, stage: &Stage, chat_id: &str) -> Option<String> {
    let chat = client.chat(&stage.project, chat_id)?;
    Some(chat.messages.last()?.text.clone())
}

#[test]
fn two_clients_see_the_same_chat() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let (mut one, mut two) = (stage.connect()?, stage.connect()?);
    stage.text(id, "Hel")?;
    stage.text(id, "lo")?;
    let rename = ChatAction::Rename {
        title: "Ours".into(),
    };
    stage.act(&mut one, &chat_id, rename)?;
    stage.act(&mut two, &chat_id, message("and then"))?;
    stage.exchange(&mut [&mut one, &mut two])?;
    for client in [&one, &two] {
        assert_eq!(title(client, &stage, &chat_id).as_deref(), Some("Ours"));
        assert_eq!(
            last_text(client, &stage, &chat_id).as_deref(),
            Some("Hello")
        );
        let chat = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
        assert_eq!(chat.prompt_queue.len(), 1);
    }
    Ok(())
}

#[test]
fn a_request_answered_twice_counts_once_and_the_second_client_hears_why() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let (mut one, mut two) = (stage.connect()?, stage.connect()?);
    let option = |option_id: &str, kind| PermissionOption {
        option_id: option_id.into(),
        label: option_id.into(),
        kind,
    };
    stage.say(AgentEvent::PermissionRequested {
        local_id: id,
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
    })?;
    stage.exchange(&mut [&mut one, &mut two])?;
    let answer = |option_id: &str| ChatAction::AnswerPermission {
        request_id: "ask".into(),
        option_id: option_id.into(),
    };
    let first = stage.act(&mut one, &chat_id, answer("yes"))?;
    let second = stage.act(&mut two, &chat_id, answer("no"))?;
    assert_eq!(first, Some(Ok(Answer::Nothing)));
    assert_eq!(second, Some(Err(ChatError::AlreadyAnswered)));
    let answers = stage.agents.commands(id);
    assert!(
        matches!(answers.as_slice(), [SessionCommand::RespondPermission { option_id, .. }]
            if option_id == "yes"),
        "{answers:?}"
    );
    let heard = stage.exchange(&mut [&mut one, &mut two])?;
    let refused = heard.iter().flat_map(|applied| &applied.replies);
    let refused = refused.filter(|(_, result)| *result == Err(ChatError::AlreadyAnswered));
    assert_eq!(refused.count(), 1);
    Ok(())
}

#[test]
fn a_lost_change_leads_to_a_new_first_state() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    let key = client
        .chat(&stage.project, &chat_id)
        .ok_or("no chat")?
        .chat_key;
    let rename = ChatAction::Rename {
        title: "Mine".into(),
    };
    stage.act(&mut client, &chat_id, rename)?;
    assert_eq!(
        stage.batches(&client).len(),
        1,
        "lost, with an answer in it"
    );
    stage.text(id, "Hello")?;
    let heard = stage.exchange(&mut [&mut client])?;

    assert_eq!(title(&client, &stage, &chat_id).as_deref(), Some("Mine"));
    assert_eq!(
        last_text(&client, &stage, &chat_id).as_deref(),
        Some("Hello")
    );
    let chat = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
    assert_eq!(
        chat.chat_key, key,
        "views keep what they know about the chat"
    );
    let answers = heard.iter().flat_map(|applied| &applied.replies);
    let renamed = answers.filter(|(_, result)| *result == Ok(Answer::Changed(true)));
    assert_eq!(renamed.count(), 1, "the lost answer comes again");
    Ok(())
}

#[test]
fn a_slow_client_gets_many_changes_as_one() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    stage.text(id, "0")?;
    stage.exchange(&mut [&mut client])?;

    let mut batches = Vec::new();
    for word in 1..=100 {
        stage.text(id, &format!(" {word}"))?;
        batches.extend(stage.batches(&client));
    }
    assert_eq!(
        batches.len() as u64,
        BATCHES_AHEAD,
        "no more than it can take"
    );
    for batch in batches {
        client.hear(&batch)?;
    }
    stage.host.update(|cx| client.speak(cx))?;
    let rest = stage.batches(&client);
    let [rest] = rest.as_slice() else {
        return Err(format!("{} batches", rest.len()).into());
    };
    let added = rest.changes.iter().filter(|change| {
        matches!(
            change,
            Change::Chat {
                change: ChatChange::Text { .. },
                ..
            }
        )
    });
    assert_eq!(added.count(), 1, "{rest:?}");
    client.hear(rest)?;
    stage.exchange(&mut [&mut client])?;
    let text = last_text(&client, &stage, &chat_id).unwrap_or_default();
    assert!(
        text.starts_with("0 1 2 ") && text.ends_with(" 100"),
        "{text}"
    );
    Ok(())
}

#[test]
fn streamed_text_is_sent_only_as_what_was_added() -> TestResult {
    let stage = Stage::new()?;
    let (id, _) = stage.working()?;
    let mut client = stage.connect()?;
    let long = "word ".repeat(10_000);
    stage.text(id, &long)?;
    stage.exchange(&mut [&mut client])?;
    stage.text(id, "end")?;
    let batches = stage.batches(&client);
    let [batch] = batches.as_slice() else {
        return Err(format!("{} batches", batches.len()).into());
    };
    let size = serde_json::to_string(batch)?.len();
    assert!(size < 1_000, "{size} bytes for three letters");
    Ok(())
}

#[test]
fn a_client_that_takes_no_answers_is_disconnected() -> TestResult {
    let stage = Stage::new()?;
    let client = stage.connect()?;
    stage.host.update(|cx| {
        for number in 1..=(OPEN_REQUESTS as u64 + 1) {
            let command = Command::CancelLimitWaits;
            receive(client.id, ToLogic::Request { number, command }, cx);
        }
        assert!(cx.global::<Clients>().list.is_empty());
    });
    Ok(())
}

#[test]
fn what_the_user_does_shows_at_once_and_goes_back_when_it_is_refused() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    let key = client
        .chat(&stage.project, &chat_id)
        .ok_or("no chat")?
        .chat_key;
    let now = Clock::system();
    let rename = |title: &str| ChatAction::Rename {
        title: title.into(),
    };

    // Before the logic hears anything.
    client.copy.act(key, rename("New"), now)?;
    client.copy.act(key, message("next"), now)?;
    let shown = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
    assert_eq!((shown.title.as_str(), shown.prompt_queue.len()), ("New", 1));
    let waiting = shown.prompt_queue.iter().next().ok_or("no message")?.id;
    client
        .copy
        .act(key, ChatAction::RemoveQueued { id: waiting }, now)?;
    let shown = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
    assert_eq!(shown.prompt_queue.len(), 0);
    stage.host.update(|cx| client.speak(cx))?;
    stage.exchange(&mut [&mut client])?;
    assert_eq!(title(&client, &stage, &chat_id).as_deref(), Some("New"));

    // The chat goes meanwhile: the message and the title go back.
    stage
        .host
        .update(|cx| AgentRegistry::begin_rewind(&stage.project, id, cx));
    stage.exchange(&mut [&mut client])?;
    let provider = ChatAction::SwitchProvider {
        provider: ProviderId::Codex,
    };
    let number = client.copy.act(key, provider, now)?;
    let shown = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
    assert_eq!(shown.provider, ProviderId::Codex);
    stage.host.update(|cx| client.speak(cx))?;
    let heard = stage.exchange(&mut [&mut client])?;
    let shown = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
    assert_eq!(shown.provider, ProviderId::Claude);
    let mut answers = heard.iter().flat_map(|applied| &applied.replies);
    assert!(answers.any(|(answered, result)| *answered == number && result.is_err()));
    Ok(())
}

#[test]
fn a_sent_message_shows_before_the_answer_and_only_once() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    stage.say(AgentEvent::TurnCompleted {
        local_id: id,
        stop_reason: Some("end_turn".into()),
    })?;
    let mut client = stage.connect()?;
    let chat = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
    let (key, before) = (chat.chat_key, chat.message_count());
    client.copy.act(key, message("again"), Clock::system())?;
    let chat = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
    assert_eq!(chat.run_state, AgentRunState::Working);
    assert_eq!(chat.message_count(), before + 1);
    assert_eq!(
        last_text(&client, &stage, &chat_id).as_deref(),
        Some("again")
    );
    stage.host.update(|cx| client.speak(cx))?;
    stage.exchange(&mut [&mut client])?;
    let chat = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
    assert_eq!(chat.message_count(), before + 1);
    Ok(())
}

#[test]
fn a_new_chat_can_be_used_before_it_has_an_id() -> TestResult {
    let stage = Stage::new()?;
    let mut client = stage.connect()?;
    let start = StartChat::new(ProviderId::Claude);
    let (key, _) = client
        .copy
        .start(stage.project.clone(), start, "#1".into())?;
    let rename = ChatAction::Rename {
        title: "First".into(),
    };
    client.copy.act(key, rename, Clock::system())?;
    let (_, chat) = client.copy.chat(key).ok_or("no chat")?;
    assert_eq!((chat.chat_id.as_str(), chat.title.as_str()), ("", "First"));
    stage.host.update(|cx| client.speak(cx))?;
    stage.exchange(&mut [&mut client])?;
    let (_, chat) = client.copy.chat(key).ok_or("no chat")?;
    assert_ne!(chat.chat_id, "");
    assert_eq!(chat.title, "First");
    Ok(())
}

#[test]
fn a_chat_that_does_not_start_goes_away_with_everything_asked_of_it() -> TestResult {
    let stage = Stage::new()?;
    let mut client = stage.connect()?;
    stage.agents.refuse_next("no such file");
    let start = StartChat::new(ProviderId::Claude);
    let (key, _) = client
        .copy
        .start(stage.project.clone(), start, "#1".into())?;
    client.copy.act(key, message("hello"), Clock::system())?;
    stage.host.update(|cx| client.speak(cx))?;
    let heard = stage.exchange(&mut [&mut client])?;
    assert!(client.copy.chat(key).is_none());
    let answers: Vec<_> = heard.iter().flat_map(|applied| &applied.replies).collect();
    assert_eq!(answers.len(), 2);
    assert!(
        answers.iter().all(|(_, result)| result.is_err()),
        "{answers:?}"
    );
    Ok(())
}

#[test]
fn a_message_somebody_edits_waits_and_the_queue_goes_on_afterwards() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    stage.act(&mut client, &chat_id, message("draft"))?;
    stage.exchange(&mut [&mut client])?;
    let chat = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
    let waiting = chat.prompt_queue.iter().next().ok_or("no message")?.id;
    let hold = |id| ChatAction::HoldQueued { id, viewer: 1 };
    stage.act(&mut client, &chat_id, hold(Some(waiting)))?;
    stage.say(AgentEvent::TurnCompleted {
        local_id: id,
        stop_reason: Some("end_turn".into()),
    })?;
    assert!(stage.agents.commands(id).is_empty(), "it is being edited");
    let edit = ChatAction::EditQueued {
        id: waiting,
        text: "final".into(),
        attachments: Vec::new(),
    };
    stage.act(&mut client, &chat_id, edit)?;
    stage.act(&mut client, &chat_id, hold(None))?;
    let sent = stage.agents.commands(id);
    assert!(
        matches!(sent.as_slice(), [SessionCommand::SendPrompt { prompt, .. }] if prompt == "final"),
        "{sent:?}"
    );
    stage.exchange(&mut [&mut client])?;
    Ok(())
}

#[test]
fn a_client_that_goes_lets_the_queue_go_on_and_ends_its_one_time_requests() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    stage.act(&mut client, &chat_id, message("draft"))?;
    stage.exchange(&mut [&mut client])?;
    let chat = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
    let waiting = chat.prompt_queue.iter().next().ok_or("no message")?.id;
    let hold = ChatAction::HoldQueued {
        id: Some(waiting),
        viewer: 1,
    };
    stage.act(&mut client, &chat_id, hold)?;
    stage.say(AgentEvent::TurnCompleted {
        local_id: id,
        stop_reason: Some("end_turn".into()),
    })?;
    let request = creso_chats_client::ephemeral::EphemeralRequest {
        provider: ProviderId::Claude,
        model: None,
        title: "Commit message".into(),
        prompt: "write it".into(),
    };
    let ask = Command::AskOnce {
        project: stage.project.clone(),
        viewer: 1,
        request,
    };
    stage.host.update(|cx| client.ask(ask, cx))?;
    stage.exchange(&mut [&mut client])?;
    let hidden = |stage: &Stage| {
        stage.host.update(|cx| {
            let registry = cx.global::<AgentRegistry>();
            let sessions = registry.workspaces.values().flat_map(|rt| &rt.sessions);
            sessions.filter(|session| session.ephemeral).count()
        })
    };
    assert_eq!(hidden(&stage), 1);
    stage.host.update(|cx| disconnect(client.id, cx));
    assert_eq!(hidden(&stage), 0);
    stage.host.run_until_parked();
    let sent = stage.agents.commands(id);
    assert!(
        matches!(sent.as_slice(), [SessionCommand::SendPrompt { prompt, .. }] if prompt == "draft"),
        "{sent:?}"
    );
    Ok(())
}

#[test]
fn a_one_time_request_is_answered_as_a_change() -> TestResult {
    let stage = Stage::new()?;
    let mut client = stage.connect()?;
    let ask = Command::AskOnce {
        project: stage.project.clone(),
        viewer: 1,
        request: creso_chats_client::ephemeral::EphemeralRequest {
            provider: ProviderId::Claude,
            model: None,
            title: "Commit message".into(),
            prompt: "write it".into(),
        },
    };
    let (number, answer) = stage.host.update(|cx| client.ask(ask, cx))?;
    assert_eq!(answer, None);
    let started = stage.agents.started();
    let id = *started.first().ok_or("not started")?;
    stage.say(AgentEvent::Connected {
        local_id: id,
        remote_session_id: "remote".into(),
        models: Vec::new(),
        config_options: Vec::new(),
        account_label: None,
        supports_images: true,
        supports_steering: true,
        resume_failed: None,
    })?;
    stage.text(id, "Fix it")?;
    stage.say(AgentEvent::TurnCompleted {
        local_id: id,
        stop_reason: Some("end_turn".into()),
    })?;
    let heard = stage.exchange(&mut [&mut client])?;
    let answers: Vec<_> = heard
        .into_iter()
        .flat_map(|applied| applied.replies)
        .collect();
    assert_eq!(
        answers,
        [(number, Ok(Answer::Once(Ok(Some("Fix it".into())))))]
    );
    Ok(())
}

#[test]
fn a_chat_nobody_reads_has_no_transcript_in_the_client() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    let read = |chats| Command::ReadChats {
        project: stage.project.clone(),
        chats,
    };
    stage.host.update(|cx| client.ask(read(Vec::new()), cx))?;
    for batch in stage.batches(&client) {
        client.hear(&batch)?;
    }
    stage.host.update(|cx| client.speak(cx))?;
    let chat = client.chat(&stage.project, &chat_id).ok_or("no chat")?;
    assert!(!chat.is_read() && chat.messages.is_empty());
    assert_eq!(chat.message_count(), 1);
    stage.text(id, "Hello")?;
    let batches = stage.batches(&client);
    assert!(!format!("{batches:?}").contains("Hello"), "{batches:?}");
    Ok(())
}

#[test]
fn news_from_the_phone_reach_the_windows() -> TestResult {
    let stage = Stage::new()?;
    let (_, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    stage.host.update(|cx| {
        cx.tell_select(&stage.project, &chat_id);
        cx.tell_show_end(&stage.project, &chat_id);
    });
    let heard = stage.exchange(&mut [&mut client])?;
    let news: Vec<_> = heard.into_iter().flat_map(|applied| applied.news).collect();
    let chat = client
        .chat(&stage.project, &chat_id)
        .ok_or("no chat")?
        .chat_key;
    let project = stage.project;
    let expected = [
        News::Select {
            project: project.clone(),
            chat_id,
        },
        News::ShowEnd { project, chat },
    ];
    assert_eq!(news, expected);
    Ok(())
}

#[test]
fn nothing_is_sent_while_nothing_changes() -> TestResult {
    let stage = Stage::new()?;
    let (id, chat_id) = stage.working()?;
    let client = stage.connect()?;
    stage.host.update(|cx| {
        // Write access that changes nothing.
        AgentRegistry::with_session_mut(&stage.project, id, cx, |_| {});
        assert!(commands::find(&stage.project, &chat_id, cx).is_ok());
    });
    assert!(stage.batches(&client).is_empty());
    Ok(())
}

#[test]
fn every_client_hears_what_a_new_version_waits_for() -> TestResult {
    let stage = Stage::new()?;
    let (_, chat_id) = stage.working()?;
    let mut client = stage.connect()?;
    let heard = |stage: &Stage, client: &mut TestClient| -> TestResult<Vec<_>> {
        let applied = stage.exchange(&mut [client])?;
        let news = applied.into_iter().flat_map(|applied| applied.news);
        let news = news.filter_map(|news| match news {
            News::NewVersion(waits) => Some(waits),
            _ => None,
        });
        let ids = |chats: Vec<HoldsUp>| chats.into_iter().map(|chat| chat.chat_id).collect();
        Ok(news
            .map(|waits| waits.map(ids))
            .collect::<Vec<Option<Vec<String>>>>())
    };
    let waits = |waits| {
        let set = |cx: &mut Cx<'_>| AgentRegistry::set_change_waits(waits, cx);
        stage.host.update(set);
    };
    waits(true);
    assert_eq!(heard(&stage, &mut client)?, [Some(vec![chat_id])]);

    // Whoever does not want to wait stops the agent.
    stage.host.update(|cx| client.ask(Command::StopWork, cx))?;
    stage.host.advance_clock(Duration::from_secs(6));
    assert_eq!(heard(&stage, &mut client)?, [Some(Vec::new())]);
    waits(false);
    assert_eq!(heard(&stage, &mut client)?, [None]);
    Ok(())
}
