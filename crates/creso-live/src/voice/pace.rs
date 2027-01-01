//! Keeps speech free of gaps on a computer that makes it only a little faster than it plays.
//!
//! The phone plays sound as it arrives, and so does this computer when it reads a reply aloud. A fast voice is always ahead of it. A slow one would run
//! dry in the middle of a word, so its sentences are played once they are complete: the user
//! waits longer before a sentence instead of hearing it in pieces.
//!
//! Even a fast voice hands over its sound in pieces of [`PIECE`], so a sentence starts once there
//! is enough to play until the next one.

use std::time::{Duration, Instant};

use super::client::{sound_bytes, sound_length};
use super::device::{GOOD_SPEED, SLOWEST_SPEED};
use super::pauses::leading_silence;
use super::tempo::Tempo;

/// The longest piece of sound the voice program makes at once is 0.64 seconds; this has some room.
const PIECE: Duration = Duration::from_millis(800);

/// Sound collected after the voice got slow in the middle of its speech, so that a short sentence is
/// interrupted once at most and a long passage does not stay silent until it is complete.
const CATCH_UP: Duration = Duration::from_secs(8);

/// Silence that belongs to the speech and not to the end of a sound.
const SHORTEST_PAUSE: Duration = Duration::from_millis(60);

/// What the phone still has to play, over the sentences of one call.
#[derive(Debug, Default)]
pub(super) struct Pace {
    /// When the phone runs out of sound.
    plays_until: Option<Instant>,
}

impl Pace {
    /// Begins a sentence at `tempo` on a voice that lately had this `speed`. Faster speech plays
    /// sooner to its end, so the voice has to be faster, too.
    pub(super) fn sentence(&mut self, speed: Option<f64>, tempo: Tempo) -> SentencePace<'_> {
        SentencePace {
            pace: self,
            waits_for_end: speed.is_some_and(|speed| speed / tempo.factor() < GOOD_SPEED),
            // The first pieces are much shorter than the later ones. Nobody measured this voice yet,
            // and a new one or a busy computer needs longer for the second than the first plays.
            lead: speed.map_or(PIECE, |speed| PIECE.div_f64(speed.max(SLOWEST_SPEED))),
            has_started: false,
            is_resuming: false,
            held: Vec::new(),
        }
    }

    /// When the phone runs out of sound.
    pub(super) const fn plays_until(&self) -> Option<Instant> {
        self.plays_until
    }

    /// The phone dropped what it had.
    pub(super) const fn silence(&mut self) {
        self.plays_until = None;
    }

    fn play(&mut self, sound: &[u8], now: Instant) {
        let start = self.plays_until.map_or(now, |until| until.max(now));
        self.plays_until = Some(start + sound_length(sound.len()));
    }

    /// How much the phone still has to play.
    fn remaining(&self, now: Instant) -> Duration {
        self.plays_until
            .map_or(Duration::ZERO, |until| until.saturating_duration_since(now))
    }

    /// For how long the phone has had nothing to play.
    fn silent_for(&self, now: Instant) -> Duration {
        self.plays_until
            .map_or(Duration::ZERO, |until| now.saturating_duration_since(until))
    }
}

/// One sentence.
#[derive(Debug)]
pub(super) struct SentencePace<'a> {
    pace: &'a mut Pace,
    /// The rest is played in one piece.
    waits_for_end: bool,
    /// How much sound the phone needs to have when the sentence starts.
    lead: Duration,
    has_started: bool,
    /// Goes on after the phone ran dry.
    is_resuming: bool,
    held: Vec<u8>,
}

impl SentencePace<'_> {
    /// Takes new sound and returns what can be played now.
    pub(super) fn push(&mut self, sound: Vec<u8>, now: Instant) -> Vec<u8> {
        if sound.is_empty() {
            // The speaker pauses, and nobody knows yet for how long.
            return sound;
        }
        if self.has_started && self.held.is_empty() && self.pace.silent_for(now) > Duration::ZERO {
            // The phone ran dry, so the speech needs a new start. While the speaker paused that is
            // no gap. Otherwise the voice got slow, for example because a build started.
            self.is_resuming = true;
            if sound_length(leading_silence(&sound)) < SHORTEST_PAUSE {
                self.lead = CATCH_UP;
            }
        }
        self.held.extend(sound);
        let starts = !self.has_started || self.is_resuming;
        let heard = self.held.len() - self.heard_silence(now);
        if self.waits_for_end
            || starts && self.pace.remaining(now) + sound_length(heard) < self.lead
        {
            return Vec::new();
        }
        self.has_started = true;
        self.is_resuming = false;
        self.release(now)
    }

    /// Returns the rest once the sentence is complete.
    pub(super) fn finish(mut self, now: Instant) -> Vec<u8> {
        self.release(now)
    }

    /// How many bytes of silence at the front of the held sound the user already heard, because
    /// the phone had nothing to play.
    fn heard_silence(&self, now: Instant) -> usize {
        if !self.has_started {
            return 0;
        }
        sound_bytes(self.pace.silent_for(now)).min(leading_silence(&self.held))
    }

    fn release(&mut self, now: Instant) -> Vec<u8> {
        self.held.drain(..self.heard_silence(now));
        if !self.held.is_empty() {
            self.pace.play(&self.held, now);
        }
        std::mem::take(&mut self.held)
    }
}

#[cfg(test)]
mod tests;
