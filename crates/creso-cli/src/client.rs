//! One chat of the chat manager, as a program in a terminal shows it: which chat it is, what
//! waits until it can be said, and what is new. Knows nothing about the terminal.
//!
//! The connection may end at any time, because the manager crashed or a newer version took over.
//! Then the chat is shown as it was until the new manager tells its state, and what was not heard
//! is said again.

mod choosing;
mod feed;
mod sending;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use creso_agents::{AgentProfilesConfig, AgentRunState};
use creso_chats_client::clock::Clock;
use creso_chats_client::connection::{LineEnd, LineEvent};
use creso_chats_client::copy::{Applied, ChatCopy, ChatKey, ChatsCopy, News, ProjectCopy};
use creso_chats_client::project::StoreLoadState;
use creso_chats_client::protocol::{
    Answer, ChatAction, ChatSettings as ToldSettings, Command, EditorState, Env, FromLogic, ToLogic,
};
use creso_chats_client::store::StoreProblem;
use creso_chats_client::words::ChatError;
use creso_manager::WorkReport;

pub(crate) use self::choosing::{ChatEntry, ChatList, Goal, Switch};
pub(crate) use self::feed::Delta;
use self::feed::Feed;
use self::sending::{Asked, Sent};
use crate::chat_settings::{ChatSettings, SettingChange};
use crate::link::{CRASHES, Crashes, LinkEvent, LinkMessage, Speaks, why_down};
use crate::place::Place;
use crate::prompts::{PendingPrompt, PromptQueue, Synced};
use crate::wording;

/// How long the last messages may take to be saved when this program ends.
const LAST_MESSAGE: Duration = Duration::from_secs(5);
/// How long the connection may take to end after that.
const LAST_WORDS: Duration = Duration::from_secs(2);
/// Whether the chat manager and its agents go on without a program that shows chats. On Windows
/// they end with the last one.
pub(crate) const GOES_ON_ALONE: bool = cfg!(unix);

/// Something to show or to do.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// Another chat is shown from now on. `opened` is its title when it is not new, and `replaces`
    /// that the user left another one for it.
    Chat {
        opened: Option<String>,
        replaces: bool,
    },
    /// The transcript goes on. `old`: that was there when the chat was opened.
    Said {
        delta: Delta,
        old: bool,
    },
    /// A message sent here is in the transcript.
    Echo(String),
    /// The agent runs, with its session and account.
    Connected {
        session: String,
        account: Option<String>,
    },
    /// The agent finished, or was stopped.
    TurnEnded,
    /// The open requests changed.
    Prompts(Synced),
    /// Something the agent wanted was allowed without asking.
    Allowed(String),
    Notice(String),
    Error(String),
    /// This message was not sent.
    Returned(String),
    /// The chats of this list to choose from, at least one.
    Chats(ChatList, Vec<ChatEntry>),
    /// Nothing can be shown, and trying again does not help.
    Failed(String),
}

/// How far the connection to the manager is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Link {
    Connecting,
    /// An older manager is still needed by these chats.
    Waiting(WorkReport),
    Up,
    /// It was lost and comes back.
    Again,
    /// It ended, and nobody connects again by itself.
    Down,
}

/// What this program was started with.
#[derive(Debug, Default)]
pub(crate) struct Wishes {
    /// The account of a new chat; `None`: the active one.
    pub(crate) profile_id: Option<String>,
    /// The agent may start subagents.
    pub(crate) delegate: bool,
    /// The agent may do everything for the messages sent here.
    pub(crate) unasked: bool,
}

/// Whether the manager was lost while the agent worked, and nothing was sent since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Interrupted {
    No,
    Yes,
    /// The user knows.
    Told,
}

type Connect = Box<dyn FnMut(u64) -> io::Result<()>>;

/// One chat of the chat manager.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about the chat, not one state"
)]
pub(crate) struct Client {
    pub(crate) settings: ChatSettings,
    pub(crate) prompts: PromptQueue,
    pub(crate) profiles: Arc<AgentProfilesConfig>,
    pub(crate) place: Place,
    told: ToldSettings,
    wishes: Wishes,
    copy: ChatsCopy,
    events: Vec<Event>,

    connect: Connect,
    line: Option<Box<dyn Speaks>>,
    link: Link,
    /// The number of the connection that counts.
    attempt: u64,
    crashes: Crashes,
    /// The manager reports each change to the list of agents holding up the same update.
    update_announced: bool,

    goal: Goal,
    current: Option<ChatKey>,
    /// No chat was shown yet: the settings are the ones this program was started with.
    is_first: bool,
    /// The user left the chat that is shown.
    replaces: bool,
    /// The chat was started here and nobody wrote in it yet.
    is_unused: bool,
    /// The chat whose transcript is sent.
    reads: Option<String>,
    feed: Feed,
    /// The transcript was here once.
    was_read: bool,
    was_connected: bool,
    was_busy: bool,
    last_error: Option<ChatError>,
    /// How many requests of the last turn were shown as allowed, and when it started. `None` before
    /// the chat was looked at: what it allowed until then is no news.
    allowed: Option<(Option<Instant>, u64)>,
    problems: Arc<[StoreProblem]>,

    asked: BTreeMap<u64, Asked>,
    changes: Vec<SettingChange>,
    switch: Option<Switch>,
    wakes: bool,
    /// Messages nobody heard yet.
    outbox: Vec<String>,
    /// Messages the lost manager may have heard.
    unsure: Vec<Sent>,
    /// Messages sent here that are not in the transcript yet.
    echoes: Vec<String>,
    interrupted: Interrupted,
}

impl Client {
    pub(crate) fn new(
        place: Place,
        profiles: AgentProfilesConfig,
        told: ToldSettings,
        (goal, settings): (Goal, ChatSettings),
        wishes: Wishes,
        connect: Connect,
    ) -> Self {
        Self {
            settings,
            prompts: PromptQueue::default(),
            profiles: Arc::new(profiles),
            place,
            told,
            wishes,
            copy: ChatsCopy::default(),
            events: Vec::new(),
            connect,
            line: None,
            link: Link::Connecting,
            attempt: 0,
            crashes: Crashes::default(),
            update_announced: false,
            goal,
            current: None,
            is_first: true,
            replaces: false,
            is_unused: false,
            reads: None,
            feed: Feed::default(),
            was_read: false,
            was_connected: false,
            was_busy: false,
            last_error: None,
            allowed: None,
            problems: Arc::default(),
            asked: BTreeMap::new(),
            changes: Vec::new(),
            switch: None,
            wakes: false,
            outbox: Vec::new(),
            unsure: Vec::new(),
            echoes: Vec::new(),
            interrupted: Interrupted::No,
        }
    }

    // The connection

    /// Finds or starts the manager.
    pub(crate) fn connect(&mut self) {
        self.attempt += 1;
        self.line = None;
        if let Err(err) = (self.connect)(self.attempt) {
            self.down(format!("No connection to the chat manager: {err}"));
        }
    }

    pub(crate) const fn link(&self) -> &Link {
        &self.link
    }

    /// Takes over what happened on the connection.
    pub(crate) fn hear(&mut self, message: LinkMessage) {
        if message.attempt != self.attempt {
            return;
        }
        match message.event {
            LinkEvent::Line(line, environment) => self.introduce(line, environment),
            LinkEvent::Event(LineEvent::Connected) => self.link = Link::Up,
            LinkEvent::Event(LineEvent::Waiting(report)) => self.link = Link::Waiting(report),
            LinkEvent::Event(LineEvent::Said(FromLogic::Changes(batch))) => {
                let applied = match self.copy.apply_answers(batch) {
                    Ok(applied) => applied,
                    Err(batch) => self.copy.apply(batch),
                };
                self.take(applied);
            }
            // Only editors are asked something.
            LinkEvent::Event(LineEvent::Said(FromLogic::Editor(_))) | LinkEvent::Closed => {}
            LinkEvent::Event(LineEvent::Refused(number)) => {
                let applied = self.copy.refuse(number, ChatError::PathNotText);
                self.take(applied);
            }
            LinkEvent::Event(LineEvent::Ended(end)) => self.ended(&end),
        }
    }

    /// Tells who this is, and asks for the project. Both are heard before anything else.
    fn introduce(&mut self, line: Box<dyn Speaks>, environment: Env) {
        let state = EditorState {
            profiles: Some(Arc::clone(&self.profiles)),
            settings: self.told.clone(),
            environment,
            ..EditorState::default()
        };
        line.say(ToLogic::Terminal(EditorState::default().changes(&state)));
        self.line = Some(line);
        self.wakes |= self.settings.holds_messages();
        self.request(
            Command::OpenProject {
                project: self.place.project.clone(),
                viewer: 1,
            },
            Asked::Other,
        );
        self.say();
    }

    fn ended(&mut self, end: &LineEnd) {
        let was_busy = self.is_working();
        self.update_announced = false;
        self.line = None;
        self.reads = None;
        let applied = self.copy.connection_lost(&ChatError::ManagerLost);
        for (number, result) in applied.replies {
            self.answered(number, result);
        }
        if let Some(why) = why_down(end) {
            self.down(why);
            return;
        }
        if was_busy {
            self.interrupted = Interrupted::Yes;
        }
        if *end == LineEnd::Lost && self.crashes.note(Instant::now()) {
            self.down(CRASHES.to_owned());
            return;
        }
        self.link = Link::Again;
        self.connect();
    }

    fn down(&mut self, why: String) {
        self.line = None;
        self.link = Link::Down;
        self.events.push(if self.current.is_some() {
            Event::Error(why)
        } else {
            Event::Failed(why)
        });
    }

    /// Stops what works in an older manager instead of waiting for it.
    pub(crate) fn change_now(&self) {
        if let Some(line) = &self.line {
            line.change_now();
        }
    }

    /// Says what is still to be said and ends the connection. The agent goes on without it.
    /// `next` waits for the next thing that happens on the connection. Returns the last words.
    pub(crate) fn finish(
        &mut self,
        mut next: impl FnMut(Duration) -> Option<LinkMessage>,
    ) -> Option<String> {
        let end = Instant::now() + LAST_MESSAGE;
        let left = |end: Instant| end.saturating_duration_since(Instant::now());
        while !self.is_settled() && !left(end).is_zero() {
            if let Some(message) = next(left(end)) {
                self.hear(message);
            }
        }
        let words = self.last_words();
        self.archive_unused();
        self.say();
        if self.line.take().is_some() {
            let end = Instant::now() + LAST_WORDS;
            let is_closed = |message: Option<LinkMessage>| {
                matches!(message, Some(message) if matches!(message.event, LinkEvent::Closed
                    | LinkEvent::Event(LineEvent::Ended(_))))
            };
            while !is_closed(next(left(end))) && !left(end).is_zero() {}
        }
        words
    }

    /// What becomes of the chat, and the way back to it.
    fn last_words(&self) -> Option<String> {
        const BACK: &str = "`cresocli --continue` in this folder goes on with this chat.";
        let unsent = self.outbox.len() + self.unsure.len();
        if unsent > 0 {
            return Some(String::from(
                "The last message was not sent: there is no connection to the chat manager.",
            ));
        }
        let chat = self.chat().filter(|chat| !chat.is_unused())?;
        let asks = self.prompts.front().is_some();
        let works = self.is_working() || chat.has_background_work(SystemTime::now());
        Some(match (asks, works) {
            (false, false) => BACK.to_owned(),
            _ if !GOES_ON_ALONE => {
                format!("The agent stops, unless CresoEdit or another cresocli is open. {BACK}")
            }
            (true, _) => format!("The agent waits for your answer. {BACK}"),
            (false, true) => format!("The agent keeps working. {BACK}"),
        })
    }

    /// Whether everything that was sent here arrived.
    pub(crate) fn is_settled(&self) -> bool {
        self.link == Link::Down
            || (self.outbox.is_empty()
                && self.unsure.is_empty()
                && !self.asked.values().any(Asked::holds_message))
    }

    fn say(&self) {
        if let Some(line) = &self.line {
            for message in self.copy.take_outgoing() {
                line.say(message);
            }
        }
    }

    /// Asks for something and remembers what the answer is for.
    fn request(&mut self, command: Command, asked: Asked) {
        match self.copy.request(command) {
            Ok(number) => {
                self.asked.insert(number, asked);
            }
            Err(error) => self.refused(&error),
        }
    }

    // What is known

    pub(crate) fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    pub(crate) fn project(&self) -> Option<&ProjectCopy> {
        self.copy.project(&self.place.project)
    }

    /// The chat that is shown.
    pub(crate) fn chat(&self) -> Option<&ChatCopy> {
        self.project()?.chat(self.current?)
    }

    /// The name of the account the chat uses.
    pub(crate) fn profile_label(&self) -> &str {
        self.chat().map_or("", |chat| &chat.profile_label)
    }

    /// Whether the agent answers, asks, or connects for a message.
    pub(crate) fn is_working(&self) -> bool {
        self.chat().is_some_and(|chat| {
            let for_message = chat.turn_started_at.is_some() || !chat.prompt_queue.is_empty();
            chat.run_state.is_busy() && (chat.run_state != AgentRunState::Connecting || for_message)
        })
    }

    /// The agent could not start or ended with an error, so nothing goes on by itself.
    pub(crate) fn has_no_agent(&self) -> bool {
        self.chat()
            .is_some_and(|chat| chat.run_state == AgentRunState::Error && !chat.hub_connected)
    }

    /// Whether the manager was lost while the agent worked.
    pub(crate) fn was_interrupted(&self) -> bool {
        self.interrupted != Interrupted::No
    }

    /// The manager tells its state, and the chats of the project are there.
    fn is_loaded(&self) -> bool {
        self.link == Link::Up
            && !self.copy.is_outdated()
            && self
                .project()
                .is_some_and(|project| project.load_state == StoreLoadState::Loaded)
    }

    /// Takes over a batch.
    fn take(&mut self, applied: Applied) {
        for (number, result) in applied.replies {
            self.answered(number, result);
        }
        for news in applied.news {
            if let News::NewVersion(waits) = news
                && !std::mem::replace(&mut self.update_announced, waits.is_some())
                && waits.is_some()
            {
                self.events.push(Event::Notice(String::from(
                    "A newer version of CresoEdit waits until the agents are done.",
                )));
            }
        }
        self.update();
    }

    /// Does what can be done now, and tells what is new.
    fn update(&mut self) {
        if self.is_loaded() {
            self.choose();
            self.read();
            self.flush();
            self.follow();
            // What the agent offers may have released something.
            self.flush();
            self.follow_problems();
            self.follow_interruption();
        }
        self.say();
    }

    /// Asks for the transcript of the chat.
    fn read(&mut self) {
        let id = self.chat().map(|chat| chat.chat_id.clone());
        let Some(id) = id.filter(|id| !id.is_empty() && self.reads.as_ref() != Some(id)) else {
            return;
        };
        self.reads = Some(id.clone());
        let project = self.place.project.clone();
        let chats = vec![id];
        self.request(Command::ReadChats { project, chats }, Asked::Other);
    }

    /// Tells what changed in the chat since the last time.
    fn follow(&mut self) {
        let prompts = self.open_prompts();
        let project = self.copy.project(&self.place.project);
        let chat = project.and_then(|project| project.chat(self.current?));
        let events = &mut self.events;
        if let Some(chat) = chat {
            // Another program may have changed the mode of the project since this one started.
            let own = chat.approval.is_some() || chat.full_auto;
            let of_project = project.and_then(|project| project.approval);
            let approval = of_project
                .filter(|_| !own)
                .unwrap_or_else(|| chat.approval_mode(&self.place.project, &self.profiles));
            let outcome = self.settings.follow(chat, approval);
            self.changes.extend(outcome.changes);
            events.extend(outcome.notices.into_iter().map(Event::Notice));
            if self.settings.is_connected() && !self.was_connected {
                self.was_connected = true;
                events.push(Event::Connected {
                    session: chat.remote_session_id.clone().unwrap_or_default(),
                    account: chat.account_label.clone(),
                });
            }
            if chat.is_read() {
                let old = !std::mem::replace(&mut self.was_read, true);
                for delta in self.feed.follow(chat.confirmed_messages()) {
                    let own = |text: &String| matches!(&delta, Delta::User(said) if said == text);
                    let echo = self.echoes.iter().position(own);
                    events.push(match echo {
                        Some(place) => Event::Echo(self.echoes.remove(place)),
                        None => Event::Said { delta, old },
                    });
                }
            }
            self.is_unused &= chat.is_unused();
            let turn = chat.turn_started_at;
            let count = chat.unasked.as_ref().map_or(0, |unasked| unasked.count);
            let (known_turn, mut known) = self.allowed.unwrap_or((turn, count));
            // The count stays after the end of a turn and starts again with the next one.
            if turn.is_some() && turn != known_turn {
                known = 0;
            }
            if let Some(unasked) = &chat.unasked {
                let new = unasked.since(known);
                events.extend(new.map(|what| Event::Allowed(what.to_owned())));
            }
            self.allowed = Some((turn.or(known_turn), count));
            if self.last_error != chat.last_error {
                self.last_error.clone_from(&chat.last_error);
                if let Some(error) = &chat.last_error {
                    self.settings.note_error(error);
                    events.push(Event::Error(wording::for_terminal(&error.to_string())));
                }
            }
        }
        let synced = self.prompts.sync(prompts);
        if synced != Synced::default() {
            self.events.push(Event::Prompts(synced));
        }
        let is_busy = self.is_working();
        if std::mem::replace(&mut self.was_busy, is_busy) && !is_busy {
            self.events.push(Event::TurnEnded);
        }
    }

    /// What the agent asks, also while a chat of the archive is being opened.
    fn open_prompts(&self) -> Vec<PendingPrompt> {
        let restoring = match &self.goal {
            Goal::Opening(id) => self.project().and_then(|p| p.restoring_chat(id)),
            _ => None,
        };
        if let Some(chat) = restoring {
            let permission = chat.permission.iter().cloned();
            let plan = chat.plan.iter().cloned().map(PendingPrompt::Plan);
            return permission
                .map(PendingPrompt::Permission)
                .chain(plan)
                .collect();
        }
        self.chat().map_or_default(|chat| {
            let permissions = chat
                .pending_permission
                .iter()
                .chain(&chat.queued_permissions);
            let plan = chat.pending_plan.iter().cloned().map(PendingPrompt::Plan);
            permissions
                .cloned()
                .map(PendingPrompt::Permission)
                .chain(plan)
                .collect()
        })
    }

    /// Tells that the running answer is lost, once its chat is there again.
    fn follow_interruption(&mut self) {
        let is_back = self.chat().is_some_and(ChatCopy::is_read);
        if self.interrupted == Interrupted::Yes && is_back && !self.is_working() {
            self.interrupted = Interrupted::Told;
            self.events.push(Event::Error(String::from(
                "The chat manager ended while the agent was working, so its answer stops here. \
                 The next message goes on.",
            )));
        }
    }

    fn follow_problems(&mut self) {
        let Some(problems) = self.project().map(|project| Arc::clone(&project.problems)) else {
            return;
        };
        let known = std::mem::replace(&mut self.problems, problems);
        for problem in self.problems.iter() {
            if !known.contains(problem) {
                self.events.push(Event::Error(wording::problem(problem)));
            }
        }
    }

    /// Does something with the chat. Returns the number of the request.
    fn act(&mut self, action: ChatAction) -> Option<u64> {
        let key = self.current?;
        self.copy
            .act(key, action, Clock::system())
            .map_err(|error| self.refused(&error))
            .ok()
    }

    fn refused(&mut self, error: &ChatError) {
        self.events
            .push(Event::Error(wording::for_terminal(&error.to_string())));
    }

    /// Takes over the answer to the request `number`.
    fn answered(&mut self, number: u64, result: Result<Answer, ChatError>) {
        if let Some(asked) = self.asked.remove(&number) {
            self.settle(asked, result);
        }
    }
}
