//! What is said: the agent's reply as it arrives, and the sentences of CresoEdit itself.

use std::time::{Duration, Instant};

use creso_remote::LiveSpeaker;

use super::{Action, Call};
use crate::speakable::{Piece, Speakable, pieces_of};
use crate::voice::VoiceEvent;

/// Silence after which CresoEdit says that the agent is still working, the first time and later.
const FIRST_FILLER: Duration = Duration::from_secs(3);
const NEXT_FILLER: Duration = Duration::from_secs(20);
const MOST_FILLERS: u8 = 3;
/// Bytes of one second of sound: 24 kHz, 16 bit, mono.
const BYTES_PER_SEC: u64 = 48_000;

/// What was said in the current turn.
#[derive(Debug)]
pub(super) struct Talk {
    splitter: Speakable,
    /// The transcript line of the reply, once it has text.
    line: Option<u32>,
    text: String,
    told_code: bool,
    told_table: bool,
    fillers: u8,
    /// Sentences the voice still has to speak.
    waiting: usize,
    /// Until when the phone plays the sound it got, or since when it is silent.
    plays_until: Instant,
    /// Sentences kept back while the user speaks.
    held: Vec<String>,
    /// The phone does not know yet that a new turn began.
    unshown_turn: bool,
}

impl Talk {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            splitter: Speakable::default(),
            line: None,
            text: String::new(),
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
        self.told_code = false;
        self.told_table = false;
        self.fillers = 0;
        self.plays_until = self.plays_until.max(now);
    }

    pub(super) const fn take_unshown_turn(&mut self) -> bool {
        std::mem::replace(&mut self.unshown_turn, false)
    }

    pub(super) fn is_silent_for(&self, pause: Duration, now: Instant) -> bool {
        self.waiting == 0 && self.held.is_empty() && now >= self.plays_until + pause
    }
}

impl Call {
    /// The agent wrote more of its reply.
    pub(crate) fn agent_text(&mut self, delta: &str) {
        if self.agent != super::AgentState::Working {
            return;
        }
        self.talk.text.push_str(delta);
        let pieces = self.talk.splitter.push(delta);
        self.say_pieces(pieces);
    }

    /// The agent does something before it goes on writing.
    pub(crate) fn agent_uses_tool(&mut self) {
        if self.agent == super::AgentState::Working {
            self.finish_reply();
            if !self.talk.text.is_empty() && !self.talk.text.ends_with("\n\n") {
                self.talk.text.push_str("\n\n");
            }
        }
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
                Piece::Say(text) => self.say(&text),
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
        let shown = self.transcript.iter_mut().rev().find(|line| line.id == id);
        if let Some(line) = shown.filter(|line| line.text != text) {
            line.text = text;
            let line = line.clone();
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

    pub(super) fn say(&mut self, text: &str) {
        if self.hearing.is_some() {
            self.talk.held.push(text.to_owned());
        } else {
            self.talk.waiting += 1;
            self.actions.push(Action::Say {
                turn: self.turn,
                text: text.to_owned(),
            });
        }
    }

    /// Says what was kept back, because the user said nothing after all.
    pub(super) fn release_held(&mut self) {
        for text in std::mem::take(&mut self.talk.held) {
            self.say(&text);
        }
    }

    /// Says that the agent still works when nothing was heard for a while.
    pub(super) fn fill_silence(&mut self, now: Instant) {
        let first = self.talk.fillers == 0 && self.talk.text.is_empty();
        let pause = if first { FIRST_FILLER } else { NEXT_FILLER };
        if self.talk.fillers < MOST_FILLERS && self.talk.is_silent_for(pause, now) {
            self.talk.fillers += 1;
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
