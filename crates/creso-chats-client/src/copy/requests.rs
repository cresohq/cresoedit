//! What a client asked for and has no answer to yet.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::predict::Prediction;
use super::{ChatCopy, ChatKey, ChatsCopy, ProjectCopy, new_key};
use crate::chat::ChatInfo;
use crate::clock::Clock;
use crate::protocol::{ChatAction, Command, OPEN_REQUESTS, StartChat, ToLogic};
use crate::words::ChatError;
use creso_agents::AgentRunState;

/// The open requests and what has to go to the logic.
#[derive(Debug, Default)]
pub(super) struct Requests {
    last: u64,
    open: BTreeMap<u64, Open>,
    outgoing: Vec<ToLogic>,
}

/// A request without an answer.
#[derive(Debug)]
pub(super) struct Open {
    /// The chat it is about.
    pub(super) chat: Option<ChatKey>,
    /// It starts this chat.
    pub(super) starts: bool,
    /// What it shows until the answer is here.
    pub(super) prediction: Option<Prediction>,
}

impl Requests {
    pub(super) fn take_outgoing(&mut self) -> Vec<ToLogic> {
        std::mem::take(&mut self.outgoing)
    }

    pub(super) fn say(&mut self, message: ToLogic) {
        self.outgoing.push(message);
    }

    pub(super) fn unanswered(&self) -> Vec<u64> {
        self.open.keys().copied().collect()
    }

    /// Keeps `open` until its answer comes and gives it a number.
    fn open(&mut self, open: Open) -> Result<u64, ChatError> {
        if self.open.len() >= OPEN_REQUESTS {
            return Err(ChatError::RegistryUnavailable);
        }
        self.last = self.last.saturating_add(1);
        self.open.insert(self.last, open);
        Ok(self.last)
    }

    pub(super) fn close(&mut self, number: u64) -> Option<Open> {
        self.open.remove(&number)
    }

    /// The changes of the request `number` are here: nothing has to be shown for it any more.
    pub(super) fn confirm(&mut self, number: u64) {
        if let Some(open) = self.open.get_mut(&number) {
            open.prediction = None;
        }
    }

    /// Gives up everything that has no answer, and returns the numbers.
    pub(super) fn give_up(&mut self) -> Vec<u64> {
        self.outgoing.clear();
        std::mem::take(&mut self.open).into_keys().collect()
    }

    /// Whether the request `number` changes what is shown until its answer is here.
    pub(super) fn shows(&self, number: u64) -> bool {
        self.open
            .get(&number)
            .is_some_and(|open| open.starts || open.prediction.is_some())
    }

    /// Whether any open request changes what is shown.
    pub(super) fn show_something(&self) -> bool {
        self.open.keys().any(|number| self.shows(*number))
    }

    /// The open requests that show something in the chat `key`, oldest first.
    pub(super) fn predictions(&self, key: ChatKey) -> impl Iterator<Item = &Prediction> {
        self.open
            .values()
            .filter(move |open| open.chat == Some(key))
            .filter_map(|open| open.prediction.as_ref())
    }
}

impl ChatsCopy {
    /// Asks the logic for something. The answer names the returned number.
    ///
    /// # Errors
    /// Returns an error when too many requests have no answer.
    pub fn request(&self, command: Command) -> Result<u64, ChatError> {
        let mut requests = self.requests.borrow_mut();
        let number = requests.open(Open {
            chat: None,
            starts: false,
            prediction: None,
        })?;
        requests.say(ToLogic::Request { number, command });
        Ok(number)
    }

    /// Whether `action` shows something at once, or has to wait for the id of the chat. Then only
    /// [`Self::act`] does it.
    #[must_use]
    pub fn shows_at_once(&self, key: ChatKey, action: &ChatAction) -> bool {
        Prediction::shows(action)
            || self
                .chat(key)
                .is_some_and(|(_, chat)| chat.chat_id.is_empty())
    }

    /// Does something with a chat that shows nothing until the logic reports it.
    ///
    /// # Errors
    /// Returns an error when the chat is not here, or too many requests have no answer.
    pub fn act_later(&self, key: ChatKey, action: ChatAction) -> Result<u64, ChatError> {
        let (project, chat) = self.chat(key).ok_or(ChatError::ChatNotOpen)?;
        self.request(Command::Chat {
            project: project.to_path_buf(),
            chat_id: chat.chat_id.clone(),
            action,
        })
    }

    /// Does something with a chat. What the user should see of it at once shows at once.
    ///
    /// # Errors
    /// Returns an error when the chat is not here, or too many requests have no answer.
    pub fn act(&mut self, key: ChatKey, action: ChatAction, now: Clock) -> Result<u64, ChatError> {
        if !self.shows_at_once(key, &action) {
            return self.act_later(key, action);
        }
        let (project, chat) = self
            .projects
            .iter_mut()
            .find_map(|(path, project)| Some((path, project.chat_mut(key)?)))
            .ok_or(ChatError::ChatNotOpen)?;
        let requests = self.requests.get_mut();
        let prediction = Prediction::shows(&action).then(|| Prediction::of(&action, now));
        let predicts = prediction.is_some();
        let number = requests.open(Open {
            chat: Some(key),
            starts: false,
            prediction,
        })?;
        if chat.chat_id.is_empty() {
            chat.held.push((number, action));
        } else {
            requests.say(ToLogic::Request {
                number,
                command: Command::Chat {
                    project: project.clone(),
                    chat_id: chat.chat_id.clone(),
                    action,
                },
            });
        }
        if predicts {
            chat.withdraw();
            chat.predict(requests);
        }
        Ok(number)
    }

    /// Starts a chat. It is there at once; its id comes with the answer.
    ///
    /// # Errors
    /// Returns an error when too many requests have no answer.
    pub fn start(
        &mut self,
        project: PathBuf,
        start: StartChat,
        title: String,
    ) -> Result<(ChatKey, u64), ChatError> {
        let key = new_key();
        let number = self.requests.get_mut().open(Open {
            chat: Some(key),
            starts: true,
            prediction: None,
        })?;
        let info = ChatInfo {
            run_state: AgentRunState::Connecting,
            profile_id: start.profile_id.clone(),
            selected_model: start.model.clone(),
            approval: start.own.approval,
            ..ChatInfo::new(
                String::new(),
                start.own.folder.clone().unwrap_or_else(|| project.clone()),
                start.provider,
                title,
            )
        };
        self.projects
            .entry(project.clone())
            .or_insert_with(|| ProjectCopy::new(project.clone()))
            .chats
            .push(ChatCopy::new(key, info));
        self.requests.get_mut().say(ToLogic::Request {
            number,
            command: Command::Start {
                project,
                chat: start,
            },
        });
        Ok((key, number))
    }
}
