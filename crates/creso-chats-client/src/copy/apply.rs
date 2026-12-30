//! Taking over what the logic reports.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_agents::ChatMessage;

use super::{ChatCopy, ChatKey, ChatsCopy, ProjectCopy, new_key};
use crate::chat::ChatInfo;
use crate::protocol::{
    Answer, Batch, Change, ChatChange, Command, HoldsUp, LimitLift, LimitResetAccount,
    MessageUpdate, Outcome, PhoneStatus, ProjectChange, ToLogic,
};
use crate::words::ChatError;

/// What a batch changed, for the program that shows it.
#[derive(Debug, Default)]
pub struct Applied {
    pub projects: BTreeMap<PathBuf, Touched>,
    /// The CLIs, models, credits, or the stored key changed.
    pub accounts: bool,
    /// What is known about the computer that runs the chats changed.
    pub computer: bool,
    pub news: Vec<News>,
    /// The answers to requests.
    pub replies: Vec<(u64, Result<Answer, ChatError>)>,
}

/// What changed in a project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one batch"
)]
pub struct Touched {
    /// Anything but the transcripts: which chats there are, or what is known about one.
    pub chats: bool,
    /// The chats whose transcripts changed.
    pub transcripts: BTreeSet<ChatKey>,
    /// A tool call changed, so a chat may have edited files.
    pub tools: bool,
    /// Turns of these chats ended.
    pub ended: BTreeSet<ChatKey>,
    /// Which chats are archived changed.
    pub archive: bool,
    /// The saved chats are here now.
    pub loaded: bool,
}

/// Something that happened, to act on once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// The chats a newer version of the manager waits for; `None` when none waits.
    NewVersion(Option<Vec<HoldsUp>>),
    /// The Remote Companion.
    Phone(PhoneStatus),
    /// An installation, an update, or a sign-in of a CLI ended.
    Cli { success: bool, message: String },
    /// The usage limit of an account is gone.
    LimitLifted {
        account: LimitResetAccount,
        lift: LimitLift,
    },
    /// Show this chat.
    Select { project: PathBuf, chat_id: String },
    /// Show the end of a chat.
    ShowEnd { project: PathBuf, chat: ChatKey },
}

/// The keys chats had before a new first state. A project may be read again only after that.
pub(super) type OldKeys = HashMap<(PathBuf, String), ChatKey>;

impl ChatsCopy {
    /// Takes over a batch of answers that change nothing here, so no view has to be drawn again.
    ///
    /// # Errors
    /// Returns any other batch, for [`Self::apply`].
    pub fn apply_answers(&self, batch: Batch) -> Result<Applied, Batch> {
        let mut requests = self.requests.borrow_mut();
        let follows = !self.lost && batch.number == self.received.get().saturating_add(1);
        if batch.first
            || !follows
            || !batch.changes.is_empty()
            || (batch.replies.iter()).any(|reply| requests.shows(reply.request))
        {
            return Err(batch);
        }
        self.received.set(batch.number);
        requests.say(ToLogic::Got(batch.number));
        let mut applied = Applied::default();
        for reply in batch.replies {
            let Some(result) = reply.outcome.into_result() else {
                continue;
            };
            if requests.close(reply.request).is_some() {
                applied.replies.push((reply.request, result));
            }
        }
        Ok(applied)
    }

    /// Takes over a batch. One that does not follow the last is ignored, and the logic is asked
    /// for a new first state.
    pub fn apply(&mut self, batch: Batch) -> Applied {
        let mut applied = Applied::default();
        if !batch.first && (self.lost || batch.number != self.received.get().saturating_add(1)) {
            if batch.number > self.received.get() && !self.lost {
                self.lost = true;
                self.requests
                    .get_mut()
                    .say(ToLogic::Again(self.received.get()));
            }
            return applied;
        }
        self.received.set(batch.number);
        self.lost = false;
        self.requests.get_mut().say(ToLogic::Got(batch.number));

        self.withdraw(&mut applied);
        for reply in batch.replies {
            self.settle(reply.request, reply.outcome, &mut applied);
        }
        let before = if batch.first {
            self.start_over()
        } else {
            Vec::new()
        };
        for change in batch.changes {
            self.take_over(change, &mut applied);
        }
        // The logic reports a new chat along with its id. Otherwise it is gone again already.
        for project in self.projects.values_mut() {
            project.chats.retain(|chat| !chat.is_fresh);
        }
        for path in before {
            applied.projects.entry(path).or_default().chats = true;
        }
        for project in self.projects.values_mut() {
            for chat in &mut project.chats {
                chat.predict(self.requests.get_mut());
            }
        }
        applied
    }

    /// The request `number` was not even sent: it is answered with `error`.
    pub fn refuse(&mut self, number: u64, error: ChatError) -> Applied {
        self.answer(number, Err(error))
    }

    /// The request `number` gets this answer without a batch.
    pub fn answer(&mut self, number: u64, result: Result<Answer, ChatError>) -> Applied {
        let mut applied = Applied::default();
        if !self.requests.get_mut().shows(number) {
            if self.requests.get_mut().close(number).is_some() {
                applied.replies.push((number, result));
            }
            return applied;
        }
        self.withdraw(&mut applied);
        self.settle(number, Outcome::from(result), &mut applied);
        for project in self.projects.values_mut() {
            for chat in &mut project.chats {
                chat.predict(self.requests.get_mut());
            }
        }
        applied
    }

    /// Takes back what is only predicted.
    fn withdraw(&mut self, applied: &mut Applied) {
        for (path, project) in &mut self.projects {
            for chat in &mut project.chats {
                if chat.withdraw() {
                    applied.projects.entry(path.clone()).or_default().chats = true;
                }
            }
        }
    }

    /// Forgets everything but chats that wait for their id, and returns the known projects.
    fn start_over(&mut self) -> Vec<PathBuf> {
        let projects = std::mem::take(&mut self.projects);
        self.accounts = Arc::default();
        let mut known = Vec::with_capacity(projects.len());
        for (path, project) in projects {
            for chat in project.chats {
                if chat.chat_id.is_empty() {
                    let new = self.project_mut(&path);
                    new.chats.push(chat);
                } else {
                    self.old_keys
                        .insert((path.clone(), chat.chat_id.clone()), chat.chat_key);
                }
            }
            known.push(path);
        }
        known
    }

    fn project_mut(&mut self, path: &Path) -> &mut ProjectCopy {
        self.projects
            .entry(path.to_path_buf())
            .or_insert_with(|| ProjectCopy::new(path.to_path_buf()))
    }

    /// Ends the request `number`, or what it shows when only its changes are here.
    fn settle(&mut self, number: u64, outcome: Outcome, applied: &mut Applied) {
        let requests = self.requests.get_mut();
        let Some(result) = outcome.into_result() else {
            requests.confirm(number);
            return;
        };
        // An answer that comes twice: it was sent again because the first may have been lost.
        let Some(open) = requests.close(number) else {
            return;
        };
        if let Some(key) = open.chat.filter(|_| open.starts) {
            self.started(key, &result, applied);
        }
        applied.replies.push((number, result));
    }

    /// The new chat `key` has its id now, or did not start.
    fn started(&mut self, key: ChatKey, result: &Result<Answer, ChatError>, applied: &mut Applied) {
        let Some((path, project)) = self
            .projects
            .iter_mut()
            .find(|(_, project)| project.chat(key).is_some())
        else {
            return;
        };
        applied.projects.entry(path.clone()).or_default().chats = true;
        if let Ok(Answer::Chat(chat_id)) = result {
            // The changes of an earlier batch may have brought the chat already.
            let known = project
                .chats
                .iter()
                .position(|chat| chat.chat_id == *chat_id);
            let known = known.map(|index| project.chats.remove(index));
            let Some(chat) = project.chat_mut(key) else {
                return;
            };
            let held = std::mem::take(&mut chat.held);
            if let Some(known) = known {
                *chat = ChatCopy {
                    chat_key: key,
                    ..known
                };
            } else {
                chat.chat_id.clone_from(chat_id);
                chat.is_fresh = true;
            }
            for (number, action) in held {
                self.requests.get_mut().say(ToLogic::Request {
                    number,
                    command: Command::Chat {
                        project: path.clone(),
                        chat_id: chat_id.clone(),
                        action,
                    },
                });
            }
        } else {
            let Some(index) = project.chats.iter().position(|chat| chat.chat_key == key) else {
                return;
            };
            let chat = project.chats.remove(index);
            for (number, _) in chat.held {
                if self.requests.get_mut().close(number).is_some() {
                    let refused = result.as_ref().err().cloned();
                    let refused = refused.unwrap_or(ChatError::ChatNotOpen);
                    applied.replies.push((number, Err(refused)));
                }
            }
        }
    }

    fn take_over(&mut self, change: Change, applied: &mut Applied) {
        match change {
            Change::Project { project, change } => {
                let touched = applied.projects.entry(project.clone()).or_default();
                match change {
                    ProjectChange::Closed => {
                        // Chats that wait for their id open the project again.
                        if let Some(old) = self.projects.remove(&project) {
                            let mut chats = old.chats;
                            chats.retain(|chat| chat.chat_id.is_empty());
                            if !chats.is_empty() {
                                self.project_mut(&project).chats = chats;
                            }
                        }
                        touched.chats = true;
                    }
                    ProjectChange::Select(chat_id) => {
                        applied.news.push(News::Select { project, chat_id });
                    }
                    change => self.project_mut(&project).take_over(change, touched),
                }
            }
            Change::Chat {
                project,
                chat_id,
                change,
            } => {
                let touched = applied.projects.entry(project.clone()).or_default();
                if let ChatChange::New(info) = change {
                    self.add_chat(&project, *info);
                    touched.chats = true;
                    return;
                }
                let known = self.projects.get_mut(&project);
                let Some(chat) = known
                    .and_then(|known| known.chats.iter_mut().find(|chat| chat.chat_id == chat_id))
                else {
                    tracing::warn!("The chat logic reported a change of an unknown chat");
                    return;
                };
                if matches!(change, ChatChange::ShowEnd) {
                    let chat = chat.chat_key;
                    applied.news.push(News::ShowEnd { project, chat });
                } else {
                    chat.take_over(change, touched);
                }
            }
            Change::Clis(clis) => {
                Arc::make_mut(&mut self.accounts).clis = clis;
                applied.accounts = true;
            }
            Change::Models { provider, models } => {
                Arc::make_mut(&mut self.accounts)
                    .models
                    .insert(provider, models);
                applied.accounts = true;
            }
            Change::KeyStored(stored) => {
                Arc::make_mut(&mut self.accounts).key_stored = stored;
                applied.accounts = true;
            }
            Change::Credits {
                profile_id,
                credits,
            } => {
                Arc::make_mut(&mut self.accounts)
                    .credits
                    .insert(profile_id, credits);
                applied.accounts = true;
            }
            Change::Computer(about) => {
                self.computer = Some(Arc::new(*about));
                applied.computer = true;
            }
            Change::Phone(status) => applied.news.push(News::Phone(status)),
            Change::NewVersion(waits) => applied.news.push(News::NewVersion(waits)),
            Change::CliNotice { success, message } => {
                applied.news.push(News::Cli { success, message });
            }
            Change::LimitLifted { account, lift } => {
                applied.news.push(News::LimitLifted { account, lift });
            }
        }
    }

    fn add_chat(&mut self, project: &Path, info: ChatInfo) {
        let old = self
            .old_keys
            .remove(&(project.to_path_buf(), info.chat_id.clone()));
        let known = self.projects.get(project);
        let known = known.and_then(|known| known.chat_by_id(&info.chat_id));
        let key = known
            .map(|chat| chat.chat_key)
            .or(old)
            .unwrap_or_else(new_key);
        let chats = &mut self.project_mut(project).chats;
        let new = ChatCopy::new(key, info);
        match chats.iter_mut().find(|chat| chat.chat_key == key) {
            Some(chat) => *chat = new,
            None => chats.push(new),
        }
    }
}

impl ProjectCopy {
    fn take_over(&mut self, change: ProjectChange, touched: &mut Touched) {
        touched.chats = true;
        match change {
            ProjectChange::Loaded { state, error } => {
                touched.loaded = state == crate::project::StoreLoadState::Loaded;
                self.load_state = state;
                self.load_error = error;
            }
            ProjectChange::Problems(problems) => self.problems = problems,
            ProjectChange::Chats(order) => {
                let place: HashMap<&str, usize> = order
                    .iter()
                    .enumerate()
                    .map(|(place, id)| (id.as_str(), place))
                    .collect();
                // Chats without an id are newer than all others.
                self.chats.retain(|chat| {
                    chat.chat_id.is_empty() || place.contains_key(chat.chat_id.as_str())
                });
                self.chats.sort_by_key(|chat| {
                    place
                        .get(chat.chat_id.as_str())
                        .copied()
                        .unwrap_or(usize::MAX)
                });
            }
            ProjectChange::Hidden(counts) => self.hidden = counts,
            ProjectChange::Restoring(chats) => self.restoring = chats,
            ProjectChange::Archive(chats) => {
                self.archive = chats;
                touched.archive = true;
            }
            ProjectChange::Commands { provider, commands } => {
                self.commands.insert(provider, commands);
            }
            ProjectChange::FolderExists(exists) => self.folder_exists = exists,
            ProjectChange::Approval(mode) => self.approval = Some(mode),
            ProjectChange::Closed | ProjectChange::Select(_) => {}
        }
    }
}

impl ChatCopy {
    fn take_over(&mut self, change: ChatChange, touched: &mut Touched) {
        match change {
            ChatChange::Info(changes) => {
                let was_busy = self.run_state.is_busy();
                let turn = self.turn_started_at;
                for change in changes {
                    ChatInfo::apply(self, change);
                }
                // The next waiting message may already have started a turn of its own.
                let next = turn.is_some() && self.turn_started_at != turn;
                if was_busy && (next || !self.run_state.is_busy()) {
                    touched.ended.insert(self.chat_key);
                }
                touched.chats = true;
                return;
            }
            ChatChange::Step(step) => {
                self.step = step;
                touched.chats = true;
                return;
            }
            ChatChange::MessageCount(count) => {
                self.message_count = count;
                touched.chats = true;
                return;
            }
            ChatChange::Transcript(messages) => {
                self.messages = messages;
                self.is_read = true;
                touched.tools = true;
            }
            ChatChange::NotRead => {
                self.messages = Vec::new();
                self.is_read = false;
            }
            ChatChange::Keep(count) => {
                self.messages.truncate(count);
                touched.tools = true;
            }
            ChatChange::Message(message) => {
                touched.tools |= !message.tool_calls.is_empty();
                match self.messages.iter_mut().rfind(|old| old.id == message.id) {
                    Some(old) => *old = message,
                    None => self.messages.push(message),
                }
            }
            ChatChange::Text { id, text, thinking } => {
                if let Some(message) = self.message_mut(id) {
                    message.text.push_str(&text);
                    message.thinking.push_str(&thinking);
                }
            }
            ChatChange::Update(update) => {
                touched.tools |= !update.tool_calls.is_empty();
                if let Some(message) = self.message_mut(update.id) {
                    update.apply(message);
                }
            }
            ChatChange::Complete {
                id,
                answer_start,
                shared,
            } => match shared {
                Some(shared) => {
                    if let Some(message) = self.messages.iter_mut().rfind(|old| old.id == id) {
                        *message = shared;
                    }
                }
                None => {
                    if let Some(message) = self.message_mut(id) {
                        message.is_streaming = false;
                        message.answer_start = answer_start;
                    }
                }
            },
            ChatChange::New(_) | ChatChange::ShowEnd => return,
        }
        touched.transcripts.insert(self.chat_key);
    }

    /// The message `id` to change it. The one being written is the last.
    fn message_mut(&mut self, id: u64) -> Option<&mut ChatMessage> {
        let message = self.messages.iter_mut().rfind(|message| message.id == id)?;
        Some(Arc::make_mut(message))
    }
}

impl MessageUpdate {
    /// Takes the parts over into `message`.
    pub fn apply(self, message: &mut ChatMessage) {
        for (place, call) in self.tool_calls {
            match message.tool_calls.get_mut(place) {
                Some(old) => *old = call,
                None => message.tool_calls.push(call),
            }
        }
        message.plan = self.plan;
        message.checkpoint = self.checkpoint;
    }
}
