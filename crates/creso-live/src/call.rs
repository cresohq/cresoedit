//! The course of a call: whose turn it is, what is said next, and what the phone shows.
//!
//! It has no threads and no clock. What happens goes in as method calls with the current time,
//! and what has to be done comes out as [`Action`]s.
//!
//! The call is only a voice for a chat. The chat works on its own: silencing the voice, hanging
//! up, or a lost connection never stops it, and what the user says is a message like any other.

mod reply;
mod requests;
mod talk;
#[cfg(test)]
mod tests;
mod understanding;

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use creso_remote::{LiveRequest, LiveServerMessage, LiveSpeaker, LiveState};

use crate::chat::ChatEvent;
use crate::phrases::Language;
use reply::Reply;
use requests::{Requests, Said};
use talk::Talk;
use understanding::Understanding;

/// How long the chat may take to begin to work on a message.
const START_LIMIT: Duration = Duration::from_mins(1);
/// How long the phone's last sign of speech keeps CresoEdit from talking.
const HEARING_LIMIT: Duration = Duration::from_secs(20);
/// Quiet before CresoEdit asks about a request.
const PAUSE_BEFORE_QUESTION: Duration = Duration::from_millis(800);
/// Quiet after an interruption before CresoEdit talks again by itself.
const PAUSE_LIMIT: Duration = Duration::from_secs(10);
/// Lines kept for a phone that reconnects.
const LONGEST_TRANSCRIPT: usize = 2000;

/// Something to do for the call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    /// Send a message to the phone.
    Send(LiveServerMessage),
    /// Play sound on the phone.
    Play { turn: u32, pcm: Vec<u8> },
    /// Stop the voice and skip what it still had to say.
    BeginTurn(u32),
    /// Speak a sentence.
    Say {
        turn: u32,
        text: String,
        /// Whether it may be spoken in one go with its neighbors.
        joins: bool,
    },
    /// Send a message to the chat, then report a failure with [`Call::not_sent`].
    Prompt(String),
    /// Stop the running turn of the chat.
    Cancel,
    /// Answer a request, then report with [`Call::request_answered`].
    Answer {
        request: Box<LiveRequest>,
        accepted: bool,
    },
}

/// What the agent of the chat does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    Idle,
    /// It got a message from the call and has not begun yet.
    Asked {
        until: Instant,
    },
    Working,
}

/// How the call is shown on the phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CallInfo {
    pub(crate) call_id: String,
    pub(crate) agent: String,
    pub(crate) voice: String,
    pub(crate) voices: Vec<String>,
    /// Whether the phone should send what the user says as sound.
    pub(crate) takes_sound: bool,
}

#[derive(Debug, Clone)]
struct Line {
    id: u32,
    who: LiveSpeaker,
    text: String,
}

/// What was said in this call. The chat keeps its own history.
#[derive(Debug, Default)]
struct Transcript {
    lines: VecDeque<Line>,
    next_id: u32,
}

impl Transcript {
    fn add(&mut self, who: LiveSpeaker, text: String) -> Line {
        let id = self.next_id;
        self.next_id = id.wrapping_add(1);
        if self.lines.len() >= LONGEST_TRANSCRIPT {
            self.lines.pop_front();
        }
        let line = Line { id, who, text };
        self.lines.push_back(line.clone());
        line
    }

    /// Replaces the text of a line. Returns the line if that changed it.
    fn change(&mut self, id: u32, text: &str) -> Option<Line> {
        let line = self.lines.iter_mut().rev().find(|line| line.id == id)?;
        if line.text == text {
            return None;
        }
        text.clone_into(&mut line.text);
        Some(line.clone())
    }
}

/// One call.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about the phone, the voice, and the chat"
)]
pub(crate) struct Call {
    info: CallInfo,
    language: Language,
    /// Whether the phone is connected.
    online: bool,
    turn: u32,
    /// `None` until the chat was found.
    work: Option<Work>,
    voice_ready: bool,
    greeted: bool,
    /// Messages of the call that have not shown up in the chat yet.
    sent: VecDeque<String>,
    /// The user stopped the running turn.
    stopping: bool,
    /// The user asked for quiet, at most until then.
    paused: Option<Instant>,
    /// The phone can neither listen nor play.
    on_hold: bool,
    /// Since when the user speaks.
    hearing: Option<Instant>,
    /// What the user said last, while the computer still writes it down.
    understanding: Option<Understanding>,
    talk: Talk,
    reply: Reply,
    requests: Requests,
    transcript: Transcript,
    shown: (LiveState, bool),
    actions: Vec<Action>,
}

impl Call {
    pub(crate) fn new(info: CallInfo, language: Language, now: Instant) -> Self {
        let mut call = Self {
            info,
            language,
            online: true,
            turn: 0,
            work: None,
            voice_ready: false,
            greeted: false,
            sent: VecDeque::new(),
            stopping: false,
            paused: None,
            on_hold: false,
            hearing: None,
            understanding: None,
            talk: Talk::new(now),
            reply: Reply::new(language, 0),
            requests: Requests::default(),
            transcript: Transcript::default(),
            shown: (LiveState::Connecting, false),
            actions: Vec::new(),
        };
        call.show_everything();
        call
    }

    /// What has to be done since the last time.
    pub(crate) fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    /// The phone lost its connection.
    pub(crate) const fn disconnected(&mut self) {
        self.online = false;
        self.hearing = None;
    }

    /// The phone is back and knows nothing.
    pub(crate) fn reconnected(&mut self) {
        self.online = true;
        self.hearing = None;
        self.on_hold = false;
        // Nobody knows how much of it was heard.
        self.ask_again_later();
        self.show_everything();
        self.release_held();
    }

    fn show_everything(&mut self) {
        let CallInfo {
            call_id,
            agent,
            voice,
            voices,
            takes_sound,
        } = self.info.clone();
        self.send(LiveServerMessage::Started {
            call_id,
            agent,
            voice,
            voices,
            takes_sound,
        });
        for line in self.transcript.lines.clone() {
            self.send_line(&line);
        }
        for request in self.requests.all() {
            self.send(LiveServerMessage::Request(Box::new(request)));
        }
        self.send_state();
    }

    /// Something happened in the chat.
    pub(crate) fn chat(&mut self, event: ChatEvent, now: Instant) {
        match event {
            ChatEvent::Joined { working } => {
                self.work = Some(if working { Work::Working } else { Work::Idle });
                self.reply = Reply::already_running(self.language, self.talk.next_passage());
                self.greet();
            }
            ChatEvent::Message(text) => self.message_arrived(&text),
            ChatEvent::Working => {
                self.work = Some(Work::Working);
                self.stopping = false;
                self.begin_reply(now);
            }
            ChatEvent::Text(delta) => self.reply_text(&delta),
            ChatEvent::Tool(activity) => self.reply_tool(activity, now),
            ChatEvent::Ended { error } => {
                self.work = Some(Work::Idle);
                self.end_reply(error);
            }
            ChatEvent::Request(request) => self.add_request(*request),
            ChatEvent::RequestGone(id) => self.request_gone(&id),
            // The end of the call is up to its owner.
            ChatEvent::Gone => {}
        }
        self.show_state(now);
    }

    /// The chat has a new message for its agent.
    fn message_arrived(&mut self, text: &str) {
        if let Some(own) = self.sent.iter().position(|sent| sent == text) {
            self.sent.remove(own);
        } else if !text.is_empty() {
            // Typed on the phone or the computer meanwhile.
            self.add_line(LiveSpeaker::You, text.to_owned());
        }
        if self.is_working() {
            // It went into the running turn, or the next one follows without a break.
            self.finish_reply();
            self.reply = Reply::new(self.language, self.talk.next_passage());
        }
    }

    /// The user said something, right after the whole question about the request `answers` if
    /// there is one.
    pub(crate) fn user_said(&mut self, text: &str, answers: Option<&str>, now: Instant) {
        self.settle(now);
        self.hearing = None;
        let text = text.trim();
        if text.is_empty() {
            self.release_held();
            return;
        }
        self.take_turn(now);
        self.paused = None;
        self.add_line(LiveSpeaker::You, text.to_owned());
        self.reply_to(text, answers, now);
    }

    /// Does what the user wants with `text`.
    fn reply_to(&mut self, text: &str, answers: Option<&str>, now: Instant) {
        match self.answer_request(text, answers) {
            Said::Answer => {}
            Said::Message(text) => self.send_message(text, now),
        }
        self.release_held();
        self.show_state(now);
    }

    fn send_message(&mut self, text: String, now: Instant) {
        if self.is_working() && !self.requests.has_plan() {
            self.say(self.language.phrases().queued);
        } else {
            self.work = Some(Work::Asked {
                until: now + START_LIMIT,
            });
            self.talk.user_waits_since(now);
        }
        self.sent.push_back(text.clone());
        self.actions.push(Action::Prompt(text));
    }

    /// The message `text` did not reach the chat.
    pub(crate) fn not_sent(&mut self, text: &str, problem: &str, now: Instant) {
        if let Some(own) = self.sent.iter().position(|sent| sent == text) {
            self.sent.remove(own);
        }
        if matches!(self.work, Some(Work::Asked { .. })) {
            self.work = Some(Work::Idle);
        }
        self.tell_failure(problem);
        self.show_state(now);
    }

    fn tell_failure(&mut self, problem: &str) {
        self.add_line(LiveSpeaker::Host, problem.trim().to_owned());
        self.say(self.language.phrases().agent_failed);
    }

    /// The user speaks or stopped.
    pub(crate) fn hearing(&mut self, active: bool, now: Instant) {
        if active {
            self.hearing = Some(now);
        } else {
            self.hearing = None;
            self.release_held();
        }
    }

    /// The user wants quiet to say something. The chat works on.
    pub(crate) fn interrupt(&mut self, now: Instant) {
        self.take_turn(now);
        self.paused = Some(now + PAUSE_LIMIT);
        self.show_state(now);
    }

    /// The user wants the chat to stop working.
    pub(crate) fn stop_work(&mut self, now: Instant) {
        // The phone has already discarded this turn's sound, even if work just ended.
        self.take_turn(now);
        if self.is_busy() {
            self.stopping = true;
            self.actions.push(Action::Cancel);
        }
        self.show_state(now);
    }

    /// The phone is needed for something else, or free again.
    pub(crate) fn hold(&mut self, active: bool, now: Instant) {
        self.on_hold = active;
        if active {
            self.take_turn(now);
            self.show_state(now);
        } else {
            self.end_pause(now);
        }
    }

    fn end_pause(&mut self, now: Instant) {
        self.paused = None;
        self.ask_again_later();
        self.release_held();
        self.show_state(now);
    }

    /// Stops what is being said.
    fn take_turn(&mut self, now: Instant) {
        self.turn = self.turn.wrapping_add(1);
        self.actions.push(Action::BeginTurn(self.turn));
        let begun = self.talk.silence(now);
        self.reply.stop_speaking(begun);
    }

    /// The voice has loaded.
    pub(crate) fn voice_ready(&mut self, now: Instant) {
        self.voice_ready = true;
        self.greet();
        self.show_state(now);
    }

    fn greet(&mut self) {
        if self.voice_ready && self.work.is_some() && !std::mem::replace(&mut self.greeted, true) {
            let phrases = self.language.phrases();
            self.host_says(&[if self.is_working() && self.requests.is_empty() {
                phrases.already_working
            } else {
                phrases.greeting
            }]);
        }
    }

    /// Time went by. Call it several times per second.
    pub(crate) fn tick(&mut self, now: Instant) {
        self.stop_waiting_for_words(now);
        if self
            .hearing
            .is_some_and(|since| now.duration_since(since) > HEARING_LIMIT)
        {
            self.hearing = None;
            self.release_held();
        }
        if self.paused.is_some_and(|until| now >= until) && self.hearing.is_none() && !self.on_hold
        {
            self.end_pause(now);
        }
        if let Some(Work::Asked { until }) = self.work
            && now >= until
        {
            self.work = Some(Work::Idle);
            self.sent.clear();
            self.host_says(&[self.language.phrases().no_answer]);
        }
        if self.can_speak() && self.voice_ready {
            if self.talk.is_silent_for(PAUSE_BEFORE_QUESTION, now) {
                self.ask_next_request();
            }
            if self.is_busy() && self.requests.is_empty() {
                self.fill_silence(now);
            }
        }
        self.show_state(now);
    }

    /// Whether the user can hear what is said now.
    const fn can_speak(&self) -> bool {
        self.online
            && !self.on_hold
            && self.paused.is_none()
            && self.hearing.is_none()
            && self.understanding.is_none()
    }

    fn is_working(&self) -> bool {
        self.work == Some(Work::Working)
    }

    /// Whether the chat works or is about to.
    fn is_busy(&self) -> bool {
        self.work.is_some_and(|work| work != Work::Idle)
    }

    fn state(&self, now: Instant) -> LiveState {
        if !self.voice_ready || self.work.is_none() {
            LiveState::Connecting
        } else if !self.talk.is_silent_for(Duration::ZERO, now) {
            LiveState::Speaking
        } else if self.paused.is_some() {
            LiveState::Listening
        } else if self.understanding.is_some() || (self.is_busy() && self.requests.is_empty()) {
            LiveState::Working
        } else {
            LiveState::Listening
        }
    }

    fn show_state(&mut self, now: Instant) {
        let state = (self.state(now), self.is_busy());
        if self.talk.take_unshown_turn() || state != self.shown {
            self.shown = state;
            self.send_state();
        }
    }

    fn send_state(&mut self) {
        let (state, working) = self.shown;
        self.send(LiveServerMessage::State {
            turn: self.turn,
            state,
            working,
        });
    }

    fn send(&mut self, message: LiveServerMessage) {
        self.actions.push(Action::Send(message));
    }

    fn send_line(&mut self, line: &Line) {
        self.send(LiveServerMessage::Line {
            id: line.id,
            who: line.who,
            text: line.text.clone(),
        });
    }

    fn add_line(&mut self, who: LiveSpeaker, text: String) -> u32 {
        let line = self.transcript.add(who, text);
        self.send_line(&line);
        line.id
    }
}
