//! What is said now, and what waits until the user can hear it.

use std::time::{Duration, Instant};

use creso_remote::LiveSpeaker;

use super::{Action, Call};
use crate::speakable::{Piece, pieces_of};
use crate::voice::VoiceEvent;

/// Silence after which CresoEdit says that the agent is at work, right after the user said
/// something and later.
const FIRST_FILLER: Duration = Duration::from_secs(3);
const NEXT_FILLERS: [Duration; 3] = [
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
];
/// Bytes of one second of sound: 24 kHz, 16 bit, mono.
const BYTES_PER_SEC: u64 = 48_000;

/// A sentence that waits until the user can hear it.
#[derive(Debug)]
struct Held {
    text: String,
    joins: bool,
    passage: u32,
}

#[derive(Debug)]
pub(super) struct Talk {
    /// Number of the last passage: sentences that belong together.
    passages: u32,
    /// The passage of the last sentence the voice got.
    begun: Option<u32>,
    /// Sentences the voice still has to speak.
    waiting: usize,
    /// Until when the phone plays the sound it got, or since when it is silent.
    plays_until: Instant,
    held: Vec<Held>,
    /// The user said something and has heard nothing since.
    user_waits: bool,
    /// How often CresoEdit said that the agent is at work.
    fillers: usize,
    /// The phone does not know yet that a new turn began.
    unshown_turn: bool,
}

impl Talk {
    pub(super) const fn new(now: Instant) -> Self {
        Self {
            passages: 0,
            begun: None,
            waiting: 0,
            plays_until: now,
            held: Vec::new(),
            user_waits: false,
            fillers: 0,
            unshown_turn: true,
        }
    }

    pub(super) const fn next_passage(&mut self) -> u32 {
        self.passages = self.passages.wrapping_add(1);
        self.passages
    }

    /// Forgets what is being said. What waits stays, unless the user heard its beginning, which
    /// they did not want to go on. Returns the passage that ends.
    pub(super) fn silence(&mut self, now: Instant) -> Option<u32> {
        let begun = self.begun.take();
        self.held.retain(|held| Some(held.passage) != begun);
        self.waiting = 0;
        self.plays_until = now;
        self.unshown_turn = true;
        begun
    }

    pub(super) const fn take_unshown_turn(&mut self) -> bool {
        std::mem::replace(&mut self.unshown_turn, false)
    }

    /// The user waits for a reaction to what they said.
    pub(super) fn user_waits_since(&mut self, now: Instant) {
        self.user_waits = true;
        self.fillers = 0;
        self.plays_until = self.plays_until.max(now);
    }

    /// The agent begins to work.
    pub(super) fn work_begins(&mut self, now: Instant) {
        self.fillers = 0;
        self.plays_until = self.plays_until.max(now);
    }

    /// Whether the user has heard nothing for `pause`.
    pub(super) fn is_silent_for(&self, pause: Duration, now: Instant) -> bool {
        self.waiting == 0 && now >= self.plays_until + pause
    }
}

impl Call {
    /// Something CresoEdit says that belongs into the transcript as one line. Each part is
    /// spoken by itself, so nothing in one of them changes how another one is read.
    pub(super) fn host_says<T: AsRef<str>>(&mut self, parts: &[T]) {
        let parts: Vec<&str> = parts.iter().map(AsRef::as_ref).collect();
        self.add_line(LiveSpeaker::Host, parts.join(" "));
        let link = self.language.phrases().link;
        let passage = self.talk.next_passage();
        for piece in parts.into_iter().flat_map(|part| pieces_of(part, link)) {
            if let Piece::Say(text) = piece {
                self.speak(text, false, passage);
            }
        }
    }

    /// Says something of its own, not as part of a reply.
    pub(super) fn say(&mut self, text: &str) {
        let passage = self.talk.next_passage();
        self.speak(text.to_owned(), false, passage);
    }

    /// Says a sentence of `passage` as soon as the user can hear it.
    pub(super) fn speak(&mut self, text: String, joins: bool, passage: u32) {
        if !self.can_speak() || !self.talk.held.is_empty() {
            self.talk.held.push(Held {
                text,
                joins,
                passage,
            });
            return;
        }
        self.talk.user_waits = false;
        self.talk.begun = Some(passage);
        self.talk.waiting += 1;
        self.actions.push(Action::Say {
            turn: self.turn,
            text,
            joins,
        });
    }

    /// Says what was kept back, once the user can hear it.
    pub(super) fn release_held(&mut self) {
        if self.can_speak() {
            for held in std::mem::take(&mut self.talk.held) {
                self.speak(held.text, held.joins, held.passage);
            }
        }
    }

    /// Says what the agent does when nothing was heard for a while.
    pub(super) fn fill_silence(&mut self, now: Instant) {
        let first = self.talk.user_waits;
        let again = NEXT_FILLERS.get(self.talk.fillers).or(NEXT_FILLERS.last());
        let pause = if first {
            FIRST_FILLER
        } else {
            again.copied().unwrap_or(FIRST_FILLER)
        };
        if !self.talk.is_silent_for(pause, now) {
            return;
        }
        if first {
            self.say(self.language.phrases().one_moment);
        } else {
            self.talk.fillers += 1;
            self.say(self.language.still_working(self.reply.activity()));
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
