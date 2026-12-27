//! What is said: the agent's reply as it arrives, and the sentences of CresoEdit itself.

use std::time::{Duration, Instant};

use creso_remote::LiveSpeaker;

use super::{Action, Call};
use crate::speakable::{Piece, Speakable, pieces_of};
use crate::voice::VoiceEvent;

/// Silence after which CresoEdit says that the agent is still working: before the agent said
/// anything, after it said that it is going to look, and later.
const FIRST_FILLER: Duration = Duration::from_secs(3);
const LOOKING_FILLER: Duration = Duration::from_secs(7);
const NEXT_FILLER: Duration = Duration::from_secs(20);
/// A longer reply says more than that the agent is going to look.
const LONGEST_ANNOUNCEMENT: usize = 60;
/// How somebody begins who is going to look, in German and English.
const ANNOUNCING: &[&str] = &[
    "ich schaue",
    "ich schau",
    "ich sehe nach",
    "ich sehe mal",
    "ich gucke",
    "ich prüfe",
    "ich checke",
    "lass mich",
    "moment",
    "einen moment",
    "sekunde",
    "eine sekunde",
    "let me",
    "one moment",
    "one second",
    "i'll look",
    "i'll check",
    "i will look",
    "i will check",
    "i'm looking",
    "i'm checking",
];
/// Bytes of one second of sound: 24 kHz, 16 bit, mono.
const BYTES_PER_SEC: u64 = 48_000;

/// What the tools of a turn mean for its answer.
#[derive(Debug, Default)]
struct Tools {
    were_used: bool,
    /// Where the text after the last one starts.
    text_after: usize,
    /// One of them makes `CresoEdit` say what the user wants to hear.
    answer_instead: bool,
}

/// What was said in the current turn.
#[derive(Debug)]
pub(super) struct Talk {
    splitter: Speakable,
    /// The transcript line of the reply, once it has text.
    line: Option<u32>,
    text: String,
    tools: Tools,
    /// When the agent did something last; `None` when that was after the last look at the clock.
    last_sign: Option<Instant>,
    told_code: bool,
    told_table: bool,
    fillers: u8,
    /// Sentences the voice still has to speak.
    waiting: usize,
    /// Until when the phone plays the sound it got, or since when it is silent.
    plays_until: Instant,
    /// Sentences kept back while the user speaks.
    held: Vec<(String, bool)>,
    /// The phone does not know yet that a new turn began.
    unshown_turn: bool,
}

impl Talk {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            splitter: Speakable::default(),
            line: None,
            text: String::new(),
            tools: Tools::default(),
            last_sign: Some(now),
            told_code: false,
            told_table: false,
            fillers: 0,
            waiting: 0,
            plays_until: now,
            held: Vec::new(),
            unshown_turn: true,
        }
    }

    /// The agent starts a reply. What is being said before it goes on.
    pub(super) fn agent_starts(&mut self, now: Instant) {
        self.splitter = Speakable::default();
        self.line = None;
        self.text.clear();
        self.tools = Tools::default();
        self.last_sign = Some(now);
        self.told_code = false;
        self.told_table = false;
        self.fillers = 0;
        self.plays_until = self.plays_until.max(now);
    }

    pub(super) const fn take_unshown_turn(&mut self) -> bool {
        std::mem::replace(&mut self.unshown_turn, false)
    }

    /// Whether the agent told the user something since its last tool, and not only that it is
    /// going to look.
    pub(super) fn has_answer(&self) -> bool {
        let said = self
            .text
            .get(self.tools.text_after..)
            .unwrap_or_default()
            .trim();
        self.tools.answer_instead
            || (!said.is_empty() && (self.tools.were_used || !is_announcement(said)))
    }

    /// `CresoEdit` itself says what the user wants to hear right after this turn.
    pub(super) const fn expect_no_answer(&mut self) {
        self.tools.answer_instead = true;
    }

    pub(super) const fn has_text(&self) -> bool {
        !self.text.is_empty()
    }

    /// Whether the agent did nothing for `limit`.
    pub(super) fn has_no_sign_for(&mut self, limit: Duration, now: Instant) -> bool {
        now.duration_since(*self.last_sign.get_or_insert(now)) >= limit
    }

    pub(super) fn is_silent_for(&self, pause: Duration, now: Instant) -> bool {
        self.waiting == 0 && self.held.is_empty() && now >= self.plays_until + pause
    }
}

/// Whether `delta` begins a second message: some agents send two of them in a row without any
/// space between them.
fn starts_new_message(text: &str, delta: &str) -> bool {
    let Some(before) = text.strip_suffix(['.', '!', '?']) else {
        return false;
    };
    // Not inside an abbreviation or a name such as "z.B." and "Node.JS".
    let word = before.chars().rev().take_while(|ch| ch.is_lowercase());
    word.count() >= 4 && delta.starts_with(char::is_uppercase)
}

/// Whether the agent only said that it is going to look: "Okay, ich schaue nach."
fn is_announcement(said: &str) -> bool {
    let said = said.to_lowercase().replace('’', "'");
    let begins = |part: &str| {
        ANNOUNCING.iter().any(|start| {
            let rest = part.trim_start().strip_prefix(start);
            rest.is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
        })
    };
    said.chars().count() <= LONGEST_ANNOUNCEMENT
        && !said.contains('?')
        && said.split(['.', ',', '!', ':', ';']).any(begins)
}

impl Call {
    /// The agent wrote more of its reply.
    pub(crate) fn agent_text(&mut self, delta: &str) {
        if self.agent != super::AgentState::Working {
            return;
        }
        self.talk.last_sign = None;
        let delta = if self.talk.text.is_empty() || self.talk.text.ends_with("\n\n") {
            delta.trim_start_matches('\n')
        } else {
            delta
        };
        let is_new = self.talk.splitter.is_in_text() && starts_new_message(&self.talk.text, delta);
        let mut pieces = if is_new {
            self.talk.text.push_str("\n\n");
            self.talk.splitter.finish()
        } else {
            Vec::new()
        };
        self.talk.text.push_str(delta);
        pieces.extend(self.talk.splitter.push(delta));
        self.say_pieces(pieces);
    }

    /// The agent does something before it goes on writing.
    pub(crate) fn agent_uses_tool(&mut self) {
        if self.agent == super::AgentState::Working {
            self.finish_reply();
            if !self.talk.text.is_empty() && !self.talk.text.ends_with("\n\n") {
                self.talk.text.push_str("\n\n");
            }
            self.talk.last_sign = None;
            self.talk.tools.were_used = true;
            self.talk.tools.text_after = self.talk.text.len();
        }
    }

    /// The agent works, but there is nothing to say about it.
    pub(crate) const fn agent_is_alive(&mut self) {
        self.talk.last_sign = None;
    }

    /// Says and shows what is left of the reply so far.
    pub(super) fn finish_reply(&mut self) {
        let pieces = self.talk.splitter.finish();
        self.say_pieces(pieces);
        self.show_reply();
    }

    fn say_pieces(&mut self, pieces: Vec<Piece>) {
        if pieces.is_empty() {
            return;
        }
        for piece in pieces {
            match piece {
                Piece::Say(text) => self.speak(text, true),
                Piece::Code if !self.talk.told_code => {
                    self.talk.told_code = true;
                    self.say(self.language.code());
                }
                Piece::Table if !self.talk.told_table => {
                    self.talk.told_table = true;
                    self.say(self.language.table());
                }
                Piece::Code | Piece::Table => {}
            }
        }
        self.show_reply();
    }

    /// Updates the line of the reply in the transcript.
    fn show_reply(&mut self) {
        let text = self.talk.text.trim();
        if text.is_empty() {
            return;
        }
        let text = text.to_owned();
        let Some(id) = self.talk.line else {
            self.talk.line = Some(self.add_line(LiveSpeaker::Agent, text));
            return;
        };
        let shown = self
            .transcript
            .lines
            .iter_mut()
            .rev()
            .find(|line| line.id == id);
        if let Some(line) = shown.filter(|line| line.text != text) {
            line.text = text;
            let line = line.clone();
            self.transcript.is_unsaved = true;
            self.send_line(&line);
        }
    }

    /// Something CresoEdit says that belongs into the transcript as one line. Each part is
    /// spoken by itself, so nothing in one of them changes how another one is read.
    pub(super) fn host_says<T: AsRef<str>>(&mut self, parts: &[T]) {
        let parts: Vec<&str> = parts.iter().map(AsRef::as_ref).collect();
        self.add_line(LiveSpeaker::Host, parts.join(" "));
        for piece in parts.into_iter().flat_map(pieces_of) {
            if let Piece::Say(text) = piece {
                self.say(&text);
            }
        }
    }

    /// Says something of its own, not as part of a reply.
    pub(super) fn say(&mut self, text: &str) {
        self.speak(text.to_owned(), false);
    }

    fn speak(&mut self, text: String, joins: bool) {
        if self.hearing.is_some() {
            self.talk.held.push((text, joins));
        } else {
            self.talk.waiting += 1;
            self.actions.push(Action::Say {
                turn: self.turn,
                text,
                joins,
            });
        }
    }

    /// Says what was kept back, because the user said nothing after all.
    pub(super) fn release_held(&mut self) {
        for (text, joins) in std::mem::take(&mut self.talk.held) {
            self.speak(text, joins);
        }
    }

    /// Says that the agent still works when nothing was heard for a while.
    pub(super) fn fill_silence(&mut self, now: Instant) {
        let first = self.talk.fillers == 0 && self.talk.text.is_empty();
        let pause = if first {
            FIRST_FILLER
        } else if self.talk.fillers == 0 && !self.talk.has_answer() {
            LOOKING_FILLER
        } else {
            NEXT_FILLER
        };
        if self.talk.is_silent_for(pause, now) {
            self.talk.fillers = self.talk.fillers.saturating_add(1);
            self.say(self.language.still_working(!first));
        }
    }

    /// The voice made sound or finished a sentence.
    pub(crate) fn voice(&mut self, event: VoiceEvent, now: Instant) {
        match event {
            VoiceEvent::Ready => self.voice_ready(now),
            VoiceEvent::Sound { turn, pcm } if turn == self.turn && self.online => {
                let bytes = u64::try_from(pcm.len()).unwrap_or_default();
                let length = Duration::from_micros(bytes * 1_000_000 / BYTES_PER_SEC);
                self.talk.plays_until = self.talk.plays_until.max(now) + length;
                self.actions.push(Action::Play { turn, pcm });
            }
            VoiceEvent::Spoken { turn } if turn == self.turn => {
                self.talk.waiting = self.talk.waiting.saturating_sub(1);
            }
            // The end of the call is up to its owner.
            VoiceEvent::Sound { .. }
            | VoiceEvent::Spoken { .. }
            | VoiceEvent::TooSlow
            | VoiceEvent::Failed(_) => {}
        }
        self.show_state(now);
    }
}
