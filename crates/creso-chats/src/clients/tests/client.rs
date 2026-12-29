//! A client in a test: its copy, and the messages both ways as JSON.

use std::error::Error;
use std::path::Path;

use creso_chats_client::clock::Clock;
use creso_chats_client::copy::{Applied, ChatCopy, ChatsCopy};
use creso_chats_client::protocol::{Answer, Batch, ChatAction, Command, ToLogic};

use crate::agent_registry::AgentRegistry;
use crate::clients::{ClientId, Clients, connect, receive};
use crate::context::Cx;
use crate::words::ChatError;

pub(in crate::clients) type TestResult<T = ()> = Result<T, Box<dyn Error>>;

pub(in crate::clients) struct TestClient {
    pub(in crate::clients) id: ClientId,
    pub(in crate::clients) copy: ChatsCopy,
}

/// The same message after a way through JSON.
pub(in crate::clients) fn sent<T: serde::Serialize + serde::de::DeserializeOwned>(
    message: &T,
) -> TestResult<T> {
    Ok(serde_json::from_str(&serde_json::to_string(message)?)?)
}

impl TestClient {
    pub(in crate::clients) fn new(cx: &mut Cx<'_>) -> Self {
        Self {
            id: connect(cx),
            copy: ChatsCopy::default(),
        }
    }

    /// Says everything the copy wants to say.
    pub(in crate::clients) fn speak(&self, cx: &mut Cx<'_>) -> TestResult {
        for message in self.copy.take_outgoing() {
            receive(self.id, sent::<ToLogic>(&message)?, cx);
        }
        Ok(())
    }

    pub(in crate::clients) fn hear(&mut self, batch: &Batch) -> TestResult<Applied> {
        let answers = self.copy.apply_answers(sent(batch)?);
        Ok(answers.unwrap_or_else(|batch| self.copy.apply(batch)))
    }

    /// Asks for something and returns the answer, if it is there at once.
    pub(in crate::clients) fn ask(
        &self,
        command: Command,
        cx: &mut Cx<'_>,
    ) -> TestResult<(u64, Option<Result<Answer, ChatError>>)> {
        let number = self.copy.request(command)?;
        self.speak(cx)?;
        Ok((number, self.answer(number, cx)))
    }

    /// Does something with a chat, with what the user sees at once.
    pub(in crate::clients) fn act(
        &mut self,
        project: &Path,
        chat_id: &str,
        action: ChatAction,
        cx: &mut Cx<'_>,
    ) -> TestResult<(u64, Option<Result<Answer, ChatError>>)> {
        let Some(chat) = self.chat(project, chat_id) else {
            let command = Command::Chat {
                project: project.to_path_buf(),
                chat_id: chat_id.to_owned(),
                action,
            };
            return self.ask(command, cx);
        };
        let clock = Clock {
            now: cx.now(),
            time: cx.time(),
        };
        let key = chat.chat_key;
        let number = self.copy.act(key, action, clock)?;
        self.speak(cx)?;
        Ok((number, self.answer(number, cx)))
    }

    /// The answer to request `number` that waits for this client. `Nothing` also when it was
    /// taken and the answer follows.
    fn answer(&self, number: u64, cx: &Cx<'_>) -> Option<Result<Answer, ChatError>> {
        let client = cx.global::<Clients>().list.get(&self.id)?;
        let mut replies = client.waiting.replies.iter();
        let reply = replies.find(|reply| reply.request == number)?;
        let result = reply.outcome.clone().into_result();
        Some(result.unwrap_or(Ok(Answer::Nothing)))
    }

    pub(in crate::clients) fn chat(&self, project: &Path, chat_id: &str) -> Option<&ChatCopy> {
        self.copy.project(project)?.chat_by_id(chat_id)
    }

    /// Checks that the copy is what the logic has.
    pub(in crate::clients) fn check(&self, cx: &Cx<'_>) -> TestResult {
        let Some(registry) = cx.try_global::<AgentRegistry>() else {
            return Ok(());
        };
        let known: Vec<_> = self.copy.projects().map(|(path, _)| path).collect();
        let held: Vec<_> = registry.workspaces.keys().collect();
        assert_eq!(known, held, "projects");
        for (path, runtime) in &registry.workspaces {
            let project = self.copy.project(path).ok_or("no project")?;
            assert_eq!(project.load_state, runtime.load_state);
            assert_eq!(project.load_error.as_ref(), runtime.saved.load_error());
            assert_eq!(project.problems, *runtime.saved.problems());
            let archived = |chats: &[creso_agents::ArchivedChat]| {
                let chats = chats.iter();
                chats
                    .map(|chat| (chat.id.clone(), chat.title.clone(), chat.updated_at_secs))
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                archived(&project.archive),
                archived(runtime.saved.archived_chats()),
                "archive"
            );
            let sessions = runtime.sessions.iter().filter(|chat| !chat.ephemeral);
            let sessions: Vec<_> = sessions.collect();
            assert_eq!(project.chats.len(), sessions.len(), "chats");
            for (chat, session) in project.chats.iter().zip(sessions) {
                let mut info = (**chat).clone();
                // JSON carries a point of the wall clock, which is not as exact.
                assert_eq!(
                    info.turn_started_at.is_some(),
                    session.turn_started_at.is_some()
                );
                info.turn_started_at = session.turn_started_at;
                assert_eq!(&info, session.info());
                assert_eq!(chat.message_count(), session.messages.len());
                let now = cx.time();
                assert_eq!(
                    chat.activity(now),
                    session.info().activity(&session.step(), now)
                );
                if chat.is_read() {
                    assert_eq!(&chat.messages, &**session.messages);
                }
                assert_eq!(
                    project.commands(chat),
                    runtime.session_commands(session),
                    "commands"
                );
            }
            let profiles = cx.profiles().cloned().unwrap_or_default();
            let now = cx.time();
            assert_eq!(
                project.status_counts(&profiles, now),
                runtime.status_counts(&profiles, now)
            );
            assert_eq!(project.work(now), runtime.work(now));
        }
        Ok(())
    }

    /// Reads the transcripts of all chats that are open.
    pub(in crate::clients) fn read_all(&self, cx: &mut Cx<'_>) -> TestResult {
        let unread: Vec<_> = self
            .copy
            .projects()
            .filter(|(_, project)| project.chats.iter().any(|chat| !chat.is_read()))
            .map(|(path, project)| {
                let chats = project.chats.iter().map(|chat| chat.chat_id.clone());
                (path.to_path_buf(), chats.collect())
            })
            .collect();
        for (project, chats) in unread {
            self.ask(Command::ReadChats { project, chats }, cx)?;
        }
        Ok(())
    }
}
