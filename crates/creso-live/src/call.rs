//! The course of a call: whose turn it is, what is said next, and what the phone shows.
//!
//! It has no threads and no clock. What happens goes in as method calls with the current time,
//! and what has to be done comes out as [`Action`]s.

mod announcement;
mod requests;
mod talk;
#[cfg(test)]
mod tests;
mod understanding;

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use creso_remote::{LiveLine, LiveRequest, LiveServerMessage, LiveSpeaker, LiveState};

use crate::brief::NO_ANSWER;
use crate::phrases::Language;
use requests::Requests;
use talk::Talk;
use understanding::Understanding;

/// How long an agent may take to stop its turn before the next prompt is sent anyway.
const STOP_LIMIT: Duration = Duration::from_secs(10);
/// How long the end of a failed turn may take to arrive after its error.
const ERROR_LIMIT: Duration = Duration::from_secs(2);
/// How long an agent may work without a sign of life before its turn is given up.
const ANSWER_LIMIT: Duration = Duration::from_mins(2);
/// How long the phone's last sign of speech keeps CresoEdit from talking.
const HEARING_LIMIT: Duration = Duration::from_secs(20);
/// Quiet before CresoEdit starts to talk about something new.
const PAUSE_BEFORE_NEWS: Duration = Duration::from_millis(1500);
/// Quiet after an interruption before CresoEdit talks again by itself.
const PAUSE_LIMIT: Duration = Duration::from_secs(10);
/// Lines kept for a phone that reconnects and for later calls.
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
    /// Send a prompt to the agent of the call.
    Prompt(String),
    /// Stop the running turn of the agent.
    Cancel,
    /// Answer another agent's request, then report with [`Call::request_answered`].
    Answer {
        request: Box<LiveRequest>,
        accepted: bool,
    },
}

/// What the agent of the call does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AgentState {
    Starting,
    Idle,
    Working,
    /// Its turn was stopped or failed; the end has not arrived.
    Stopping {
        until: Instant,
    },
}

/// How the call is shown on the phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CallInfo {
    pub(crate) call_id: String,
    pub(crate) conversation_id: String,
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

/// Everything that was said, also in earlier calls of the conversation.
#[derive(Debug)]
struct Transcript {
    lines: VecDeque<Line>,
    next_id: u32,
    /// It changed since it was saved.
    is_unsaved: bool,
}

impl Transcript {
    fn new(earlier: Vec<LiveLine>) -> Self {
        let lines: VecDeque<Line> = (0..)
            .zip(earlier)
            .map(|(id, LiveLine { who, text })| Line { id, who, text })
            .collect();
        Self {
            next_id: lines.back().map_or(0, |line| line.id + 1),
            lines,
            is_unsaved: false,
        }
    }

    fn add(&mut self, who: LiveSpeaker, text: String) -> Line {
        let id = self.next_id;
        self.next_id = id.wrapping_add(1);
        self.is_unsaved = true;
        if self.lines.len() >= LONGEST_TRANSCRIPT {
            self.lines.pop_front();
        }
        let line = Line { id, who, text };
        self.lines.push_back(line.clone());
        line
    }

    /// Replaces the text of a line.
    fn change(&mut self, id: u32, text: &str) -> Option<Line> {
        let line = self.lines.iter_mut().rev().find(|line| line.id == id)?;
        text.clone_into(&mut line.text);
        self.is_unsaved = true;
        Some(line.clone())
    }
}

/// What the agent still has to tell the user.
#[derive(Debug, Default)]
struct Owed {
    /// News, told one at a time and only when it is quiet.
    news: VecDeque<String>,
    /// The news the agent is telling.
    telling: Option<String>,
    /// News the agent failed to tell. A later call tries again.
    untold: Vec<String>,
    /// The agent ended its turn without an answer and was asked for it once.
    reminded: bool,
}

/// One call.
#[derive(Debug)]
pub(crate) struct Call {
    info: CallInfo,
    language: Language,
    /// Whether the phone is connected.
    online: bool,
    turn: u32,
    agent: AgentState,
    voice_ready: bool,
    /// Prompts for the agent, sent as soon as it is free.
    prompts: Vec<String>,
    /// The user asked for quiet: prompts wait for what they say next, at most until then.
    paused: Option<Instant>,
    /// The phone can neither listen nor play.
    on_hold: bool,
    owed: Owed,
    /// Since when the user speaks.
    hearing: Option<Instant>,
    /// What the user said last, while the computer still writes it down.
    understanding: Option<Understanding>,
    talk: Talk,
    requests: Requests,
    transcript: Transcript,
    shown: LiveState,
    actions: Vec<Action>,
}

impl Call {
    /// A call that goes on after `earlier`, the lines of the calls before.
    pub(crate) fn new(
        info: CallInfo,
        language: Language,
        earlier: Vec<LiveLine>,
        now: Instant,
    ) -> Self {
        let mut call = Self {
            info,
            language,
            online: true,
            turn: 0,
            agent: AgentState::Starting,
            voice_ready: false,
            prompts: Vec::new(),
            paused: None,
            on_hold: false,
            owed: Owed::default(),
            hearing: None,
            understanding: None,
            talk: Talk::new(language, now),
            requests: Requests::default(),
            transcript: Transcript::new(earlier),
            shown: LiveState::Connecting,
            actions: Vec::new(),
        };
        call.show_everything();
        call
    }

    /// What has to be done since the last time.
    pub(crate) fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    pub(crate) const fn is_waiting_for_agent(&self) -> bool {
        matches!(self.agent, AgentState::Starting)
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
    }

    fn show_everything(&mut self) {
        let CallInfo {
            call_id,
            conversation_id,
            agent,
            voice,
            voices,
            takes_sound,
        } = self.info.clone();
        self.send(LiveServerMessage::Started {
            call_id,
            conversation_id,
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
        self.send(LiveServerMessage::State {
            turn: self.turn,
            state: self.shown,
        });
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
        if let Some(prompt) = self.answer_request(text, answers) {
            self.prompts.push(prompt);
        }
        self.send_prompts(now);
        self.show_state(now);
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

    /// The user wants quiet to say something.
    pub(crate) fn interrupt(&mut self, now: Instant) {
        self.take_turn(now);
        self.paused = Some(now + PAUSE_LIMIT);
        self.show_state(now);
    }

    /// The phone is needed for something else, or free again.
    pub(crate) fn hold(&mut self, active: bool, now: Instant) {
        self.on_hold = active;
        if active {
            self.interrupt(now);
        } else {
            self.end_pause(now);
        }
    }

    fn end_pause(&mut self, now: Instant) {
        self.paused = None;
        self.ask_again_later();
        self.send_prompts(now);
        self.show_state(now);
    }

    /// Stops everything that is being said or worked on.
    fn take_turn(&mut self, now: Instant) {
        if let Some(news) = self.owed.telling.take()
            && !self.talk.has_text()
        {
            self.owed.news.push_front(news);
        }
        self.turn = self.turn.wrapping_add(1);
        self.actions.push(Action::BeginTurn(self.turn));
        self.talk = Talk::new(self.language, now);
        self.owed.reminded = false;
        if self.agent == AgentState::Working {
            self.stop_agent(now);
        }
    }

    fn stop_agent(&mut self, now: Instant) {
        self.actions.push(Action::Cancel);
        self.agent = AgentState::Stopping {
            until: now + STOP_LIMIT,
        };
    }

    fn send_prompts(&mut self, now: Instant) {
        if self.agent == AgentState::Idle && self.has_prompts() {
            let prompt = std::mem::take(&mut self.prompts).join("\n\n");
            self.actions.push(Action::Prompt(prompt));
            self.agent = AgentState::Working;
            self.talk.agent_starts(now);
        }
    }

    const fn has_prompts(&self) -> bool {
        self.paused.is_none() && self.understanding.is_none() && !self.prompts.is_empty()
    }

    /// The agent is ready for its first prompt.
    pub(crate) fn agent_ready(&mut self, now: Instant) {
        if self.agent == AgentState::Starting {
            self.agent = AgentState::Idle;
            self.greet();
            self.send_prompts(now);
            self.show_state(now);
        }
    }

    /// The agent ended its turn.
    pub(crate) fn agent_done(&mut self, now: Instant) {
        match self.agent {
            AgentState::Working => {
                self.finish_reply();
                self.expect_answer();
            }
            AgentState::Stopping { .. } => {}
            AgentState::Starting | AgentState::Idle => return,
        }
        self.agent = AgentState::Idle;
        self.send_prompts(now);
        self.show_state(now);
    }

    /// Asks the agent once more when it said nothing after its last tool, or only that it is
    /// going to look: the user would wait for an answer that never comes.
    fn expect_answer(&mut self) {
        if self.talk.has_answer() {
            self.owed.reminded = false;
            self.owed.telling = None;
        } else if std::mem::replace(&mut self.owed.reminded, true) {
            self.give_up_answer();
            self.host_says(&[self.language.phrases().no_answer]);
        } else {
            self.prompts.insert(0, NO_ANSWER.to_owned());
        }
    }

    /// No answer comes any more.
    fn give_up_answer(&mut self) {
        self.owed.reminded = false;
        self.owed.untold.extend(self.owed.telling.take());
    }

    /// The turn of the agent failed.
    pub(crate) fn agent_failed(&mut self, message: &str, now: Instant) {
        if self.agent != AgentState::Working {
            return;
        }
        self.finish_reply();
        self.give_up_answer();
        self.add_line(LiveSpeaker::Host, message.trim().to_owned());
        self.say(self.language.phrases().agent_failed);
        self.agent = AgentState::Stopping {
            until: now + ERROR_LIMIT,
        };
        self.show_state(now);
    }

    /// The voice has loaded.
    pub(crate) fn voice_ready(&mut self, now: Instant) {
        self.voice_ready = true;
        self.greet();
        self.show_state(now);
    }

    fn greet(&mut self) {
        if self.voice_ready && self.agent == AgentState::Idle {
            if self.transcript.lines.is_empty() {
                self.host_says(&[self.language.phrases().greeting]);
            } else {
                self.say(self.language.phrases().greeting);
            }
        }
    }

    /// Adds something the agent should tell the user when it is quiet.
    pub(crate) fn add_news(&mut self, prompt: String) {
        self.owed.news.push_back(prompt);
    }

    /// The news the agent has not told yet.
    pub(crate) fn untold_news(&self) -> Vec<String> {
        // Once the agent talks about it, the transcript has it.
        let telling = self.owed.telling.iter().filter(|_| !self.talk.has_text());
        let untold = self
            .owed
            .untold
            .iter()
            .chain(telling)
            .chain(&self.owed.news);
        untold.cloned().collect()
    }

    pub(crate) fn agent_name(&self) -> &str {
        &self.info.agent
    }

    /// The whole transcript.
    pub(crate) fn lines(&self) -> Vec<LiveLine> {
        let line = |line: &Line| LiveLine {
            who: line.who,
            text: line.text.clone(),
        };
        self.transcript.lines.iter().map(line).collect()
    }

    /// Whether the transcript changed since the last time.
    pub(crate) const fn take_unsaved(&mut self) -> bool {
        std::mem::replace(&mut self.transcript.is_unsaved, false)
    }

    /// Time went by. Call it several times per second.
    pub(crate) fn tick(&mut self, now: Instant) {
        self.stop_waiting_for_words(now);
        if let AgentState::Stopping { until } = self.agent
            && now >= until
        {
            self.agent = AgentState::Idle;
            self.send_prompts(now);
        }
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
        if self.agent == AgentState::Working {
            if self.talk.has_no_sign_for(ANSWER_LIMIT, now) {
                self.finish_reply();
                self.give_up_answer();
                self.host_says(&[self.language.phrases().no_answer]);
                self.stop_agent(now);
            } else if self.hearing.is_none() && self.online {
                self.fill_silence(now);
            }
        }
        if self.is_quiet(now)
            && !self.ask_next_request()
            && !self.requests.is_asking()
            && let Some(news) = self.owed.news.pop_front()
        {
            self.owed.telling = Some(news.clone());
            self.prompts.push(news);
            self.send_prompts(now);
        }
        self.show_state(now);
    }

    /// Whether CresoEdit may start to talk about something new.
    fn is_quiet(&self, now: Instant) -> bool {
        self.online
            && !self.on_hold
            && self.paused.is_none()
            && self.voice_ready
            && self.agent == AgentState::Idle
            && self.prompts.is_empty()
            && self.understanding.is_none()
            && self.hearing.is_none()
            && self.talk.is_silent_for(PAUSE_BEFORE_NEWS, now)
    }

    fn state(&self, now: Instant) -> LiveState {
        if !self.voice_ready || self.agent == AgentState::Starting {
            LiveState::Connecting
        } else if !self.talk.is_silent_for(Duration::ZERO, now) {
            LiveState::Speaking
        } else if self.agent == AgentState::Working
            || self.understanding.is_some()
            || self.has_prompts()
        {
            LiveState::Working
        } else {
            LiveState::Listening
        }
    }

    fn show_state(&mut self, now: Instant) {
        let state = self.state(now);
        if self.talk.take_unshown_turn() || state != self.shown {
            self.shown = state;
            self.send(LiveServerMessage::State {
                turn: self.turn,
                state,
            });
        }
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
