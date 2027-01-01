//! Speaks sentences without gaps between or in them, for a call or for a reply that is read aloud.

use std::time::Instant;

use super::device::{GOOD_SPEED, SLOWEST_SPEED};
use super::pace::Pace;
use super::{Passage, VoiceClient, VoiceError};
use crate::phrases::Language;

/// Slow sentences or passages in a row that end the speech. A single one can come from a build that just runs.
const MOST_SLOW: u8 = 3;

/// Consecutive sentences for one listener.
#[derive(Debug)]
pub(crate) struct Speech<'a> {
    client: &'a VoiceClient,
    voice: &'a str,
    /// Of the last sentence, or measured before.
    speed: Option<f64>,
    spoken_before: bool,
    slow: u8,
    pace: Pace,
}

impl<'a> Speech<'a> {
    pub(crate) fn new(client: &'a VoiceClient, voice: &'a str) -> Self {
        Self {
            client,
            voice,
            speed: client.speed,
            spoken_before: false,
            slow: 0,
            pace: Pace::default(),
        }
    }

    /// The listener dropped what it had.
    pub(crate) const fn silence(&mut self) {
        self.pace.silence();
    }

    /// When the listener runs out of sound.
    pub(crate) const fn plays_until(&self) -> Option<Instant> {
        self.pace.plays_until()
    }

    /// How fast the next passage is spoken, in percent of the voice's own tempo.
    pub(crate) fn tempo(&self) -> u16 {
        self.client.tempo.get().percent()
    }

    /// Whether several sentences can be spoken in one go. A slow voice is only heard once it is
    /// done, so waiting for more than one sentence would take too long.
    pub(crate) fn can_join(&self) -> bool {
        let tempo = self.client.tempo.get().factor();
        self.speed.is_none_or(|speed| speed / tempo >= GOOD_SPEED)
    }

    /// Speaks `passage` until `play` returns `false`. It is also asked, with no sound, while the
    /// voice pauses or is not far enough ahead.
    ///
    /// Returns [`VoiceError::TooSlow`] when the voice cannot keep up.
    pub(crate) fn say(
        &mut self,
        passage: &Passage,
        language: Option<Language>,
        mut play: impl FnMut(Vec<u8>) -> bool,
    ) -> Result<(), VoiceError> {
        let mut is_wanted = true;
        // Asked for every passage, so a change is heard soon.
        let tempo = self.client.tempo.get();
        let mut sentence = self.pace.sentence(self.speed, tempo);
        let made = self
            .client
            .speak(passage, self.voice, language, tempo, |pcm| {
                is_wanted = play(sentence.push(pcm, Instant::now()));
                is_wanted
            });
        if is_wanted {
            is_wanted = play(sentence.finish(Instant::now()));
        }
        let made = made?;
        // One that was stopped early says little.
        let is_first = !std::mem::replace(&mut self.spoken_before, true);
        if !is_wanted {
            return Ok(());
        }
        // The first sentence also loads the rest of the model, which matters less in a passage.
        if !is_first || passage.sentences > 1 {
            self.speed = Some(made.speed());
        }
        if is_first {
            return Ok(());
        }
        self.slow = if made.speed() < SLOWEST_SPEED {
            self.slow + 1
        } else {
            0
        };
        if self.slow >= MOST_SLOW {
            return Err(VoiceError::TooSlow);
        }
        Ok(())
    }
}
