//! The connection of `cresocli remote` to the chat manager, which serves the phones: says what
//! the user wants and hears what became of it.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use creso_chats_client::connection::{LineEnd, LineEvent};
use creso_chats_client::copy::{Applied, ChatsCopy, News};
use creso_chats_client::protocol::{
    Answer, Command, EditorState, FromLogic, PhoneCommand, PhoneStatus, ToLogic,
};
use creso_chats_client::words::ChatError;

use super::Stop;
use crate::link::{Crashes, LinkEvent, LinkMessage, Speaks, why_down};
use crate::wording::older_version_works;

/// How long the connection may take to end.
const LAST_WORDS: Duration = Duration::from_secs(2);
/// The connection exists but says nothing: the user would wait for nothing.
const ANSWERS_WITHIN: Duration = Duration::from_secs(30);

/// Something that happens while the program waits.
#[cfg_attr(
    windows,
    expect(
        clippy::large_enum_variant,
        reason = "paths are larger there, and few are held"
    )
)]
pub(super) enum Happened {
    Link(LinkMessage),
    /// The user wants to leave.
    Signal,
}

pub(super) type Connect = Box<dyn FnMut(u64) -> std::io::Result<()>>;

pub(super) struct Line<'a> {
    happened: mpsc::Receiver<Happened>,
    connect: Connect,
    /// What this program tells about itself.
    told: EditorState,
    /// Shows why it takes longer.
    notice: &'a mut dyn FnMut(&str),
    says: Option<Box<dyn Speaks>>,
    is_up: bool,
    attempt: u64,
    crashes: Crashes,
    copy: ChatsCopy,
    status: PhoneStatus,
    answers: BTreeMap<u64, Result<Answer, ChatError>>,
    /// What an older version still works on, as it was shown last.
    waits_for: Option<String>,
}

impl<'a> Line<'a> {
    pub(super) fn new(
        happened: mpsc::Receiver<Happened>,
        connect: Connect,
        told: EditorState,
        notice: &'a mut dyn FnMut(&str),
    ) -> Self {
        Self {
            happened,
            connect,
            told,
            notice,
            says: None,
            is_up: false,
            attempt: 0,
            crashes: Crashes::default(),
            copy: ChatsCopy::default(),
            status: PhoneStatus::none(),
            answers: BTreeMap::new(),
            waits_for: None,
        }
    }

    /// The Companion, as the manager told last.
    pub(super) const fn status(&self) -> &PhoneStatus {
        &self.status
    }

    /// Asks the manager for something and waits until it is done. [`Stop::Again`] when the
    /// connection was lost: the next manager has not heard it.
    pub(super) fn ask(&mut self, command: PhoneCommand) -> Result<(), Stop> {
        if self.says.is_none() {
            self.connect()?;
        }
        let number = self.request(command)?;
        let mut up_since = None;
        loop {
            if let Some(answer) = self.answers.remove(&number) {
                return match answer {
                    Ok(_) => Ok(()),
                    Err(ChatError::ManagerLost) => Err(Stop::Again),
                    Err(err) => Err(Stop::Failed(err.to_string())),
                };
            }
            // An older manager may work for hours before the next one answers.
            let since = up_since.or_else(|| self.is_up.then(Instant::now));
            up_since = since;
            let until = since.map(|since| since + ANSWERS_WITHIN);
            if !self.hear_next(until)? {
                return Err(Stop::Failed(String::from(
                    "The chat manager does not answer. End the process `--chat-manager`, then try \
                     again.",
                )));
            }
        }
    }

    /// Waits until the Companion is as `wanted`, but not longer than `limit`. Returns whether it
    /// is.
    pub(super) fn wait(
        &mut self,
        limit: Duration,
        wanted: impl Fn(&PhoneStatus) -> bool,
    ) -> Result<bool, Stop> {
        let end = Instant::now() + limit;
        while !wanted(&self.status) {
            if !self.hear_next(Some(end))? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Says `last` when there is a connection and ends it, once everything was sent.
    pub(super) fn finish(&mut self, last: Option<PhoneCommand>) {
        if let Some(command) = last.filter(|_| self.says.is_some()) {
            // Whether it is heard changes nothing here: a code runs out by itself.
            let _ = self.request(command);
        }
        if self.says.take().is_none() {
            return;
        }
        let end = Instant::now() + LAST_WORDS;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.happened.recv_timeout(left) {
                Ok(Happened::Link(LinkMessage {
                    event: LinkEvent::Closed | LinkEvent::Event(LineEvent::Ended(_)),
                    ..
                }))
                | Err(_) => return,
                Ok(_) => {}
            }
        }
    }

    fn connect(&mut self) -> Result<(), Stop> {
        self.attempt += 1;
        self.is_up = false;
        (self.connect)(self.attempt)
            .map_err(|err| Stop::Failed(format!("No connection to the chat manager: {err}")))?;
        while self.says.is_none() {
            self.hear_next(None)?;
        }
        Ok(())
    }

    fn request(&self, command: PhoneCommand) -> Result<u64, Stop> {
        let number = self
            .copy
            .request(Command::Phone(command))
            .map_err(|err| Stop::Failed(err.to_string()))?;
        self.say();
        Ok(number)
    }

    fn say(&self) {
        if let Some(line) = &self.says {
            for message in self.copy.take_outgoing() {
                line.say(message);
            }
        }
    }

    /// Takes over the next thing that happens. Returns false when nothing did until `end`.
    fn hear_next(&mut self, end: Option<Instant>) -> Result<bool, Stop> {
        let left = end.map(|end| end.saturating_duration_since(Instant::now()));
        let happened = match left {
            Some(left) => match self.happened.recv_timeout(left) {
                Ok(happened) => happened,
                Err(mpsc::RecvTimeoutError::Timeout) => return Ok(false),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Stop::Interrupted),
            },
            None => self.happened.recv().map_err(|_| Stop::Interrupted)?,
        };
        match happened {
            Happened::Signal => return Err(Stop::Interrupted),
            Happened::Link(message) if message.attempt == self.attempt => {
                self.hear(message.event)?;
            }
            Happened::Link(_) => {}
        }
        Ok(true)
    }

    fn hear(&mut self, event: LinkEvent) -> Result<(), Stop> {
        match event {
            LinkEvent::Line(line, environment) => {
                self.told.environment = environment;
                let changes = EditorState::default().changes(&self.told);
                line.say(ToLogic::Terminal(changes));
                self.says = Some(line);
            }
            LinkEvent::Event(LineEvent::Connected) => self.is_up = true,
            LinkEvent::Event(LineEvent::Waiting(report)) => {
                let works = older_version_works(&report, "it goes on after that");
                if self.waits_for.as_ref() != Some(&works) {
                    (self.notice)(&works);
                    self.waits_for = Some(works);
                }
            }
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
            LinkEvent::Event(LineEvent::Ended(end)) => return Err(self.ended(&end)),
        }
        Ok(())
    }

    fn take(&mut self, applied: Applied) {
        for news in applied.news {
            if let News::Phone(status) = news {
                self.status = status;
            }
        }
        self.answers.extend(applied.replies);
        self.say();
    }

    fn ended(&mut self, end: &LineEnd) -> Stop {
        self.says = None;
        self.copy = ChatsCopy::default();
        self.answers.clear();
        self.status = PhoneStatus::none();
        if let Some(why) = why_down(end) {
            return Stop::Failed(why);
        }
        if *end == LineEnd::Lost && self.crashes.note(Instant::now()) {
            return Stop::Failed(String::from(
                "The chat manager ended several times in a row. Its log tells more.",
            ));
        }
        Stop::Again
    }
}

/// What a program in a terminal tells the manager.
pub(super) fn told(
    profiles: creso_agents::AgentProfilesConfig,
    settings: creso_chats_client::protocol::ChatSettings,
) -> EditorState {
    EditorState {
        profiles: Some(Arc::new(profiles)),
        settings,
        ..EditorState::default()
    }
}
