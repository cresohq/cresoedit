//! Speaks sentences without gaps between or in them, for a call or for a reply that is read aloud.

use std::time::Instant;

use super::device::SLOWEST_SPEED;
use super::pace::Pace;
use super::{VoiceClient, VoiceError};
use crate::phrases::Language;

/// Slow sentences in a row that end the speech. A single one can come from a build that just runs.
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

    /// Speaks `text` until `play` returns `false`. It is also asked, with no sound, while the
    /// voice pauses or is not far enough ahead.
    ///
    /// Returns [`VoiceError::TooSlow`] when the voice cannot keep up.
    pub(crate) fn say(
        &mut self,
        text: &str,
        language: Option<Language>,
        mut play: impl FnMut(Vec<u8>) -> bool,
    ) -> Result<(), VoiceError> {
        let mut is_wanted = true;
        // Asked for every sentence, so a change is heard soon.
        let tempo = self.client.tempo.get();
        let mut sentence = self.pace.sentence(self.speed, tempo);
        let made = self.client.speak(text, self.voice, language, tempo, |pcm| {
            is_wanted = play(sentence.push(pcm, Instant::now()));
            is_wanted
        });
        if is_wanted {
            is_wanted = play(sentence.finish(Instant::now()));
        }
        let made = made?;
        // The first sentence also loads the rest of the model, and one that was stopped early
        // says little.
        if !std::mem::replace(&mut self.spoken_before, true) || !is_wanted {
            return Ok(());
        }
        self.speed = Some(made.speed());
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
