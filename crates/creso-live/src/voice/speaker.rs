//! Speaks sentences one after another on a thread of its own.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use super::device::SLOWEST_SPEED;
use super::pace::Pace;
use super::{VoiceClient, VoiceError};
use crate::phrases::Language;

/// Slow sentences in a row that end the call. A single one can come from a build that just runs.
const MOST_SLOW: u8 = 3;

/// What the voice reports while it works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VoiceEvent {
    /// The model is loaded.
    Ready,
    /// Sound of a sentence of `turn`.
    Sound { turn: u32, pcm: Vec<u8> },
    /// A sentence of `turn` was spoken or skipped.
    Spoken { turn: u32 },
    /// The computer makes sound more slowly than it plays.
    TooSlow,
    /// The voice does not work.
    Failed(String),
}

struct Sentence {
    turn: u32,
    text: String,
}

/// Queue of the sentences to speak. Dropping it ends its thread after the current sentence.
#[derive(Debug)]
pub(crate) struct Speaker {
    sentences: mpsc::Sender<Sentence>,
    /// Sentences of earlier turns are skipped.
    turn: Arc<AtomicU32>,
}

impl Speaker {
    /// Starts the voice with `start` on a new thread and reports to `events`.
    pub(crate) fn new(
        voice: String,
        language: Language,
        start: impl FnOnce() -> Result<VoiceClient, VoiceError> + Send + 'static,
        events: impl Fn(VoiceEvent) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (sentences, queue) = mpsc::channel::<Sentence>();
        let turn = Arc::new(AtomicU32::new(0));
        let current = Arc::clone(&turn);
        thread::Builder::new()
            .name(String::from("creso-voice"))
            .spawn(move || {
                let client = match start() {
                    Ok(client) => client,
                    Err(VoiceError::TooSlow) => return events(VoiceEvent::TooSlow),
                    Err(err) => return events(VoiceEvent::Failed(err.to_string())),
                };
                events(VoiceEvent::Ready);
                speak_all(&client, (&voice, language), &queue, &current, &events);
            })?;
        Ok(Self { sentences, turn })
    }

    /// Adds a sentence.
    pub(crate) fn say(&self, turn: u32, text: String) {
        let _ = self.sentences.send(Sentence { turn, text });
    }

    /// Goes on to `turn`: stops the sentence being spoken and skips the waiting ones.
    pub(crate) fn begin(&self, turn: u32) {
        self.turn.store(turn, Ordering::Release);
    }
}

fn speak_all(
    client: &VoiceClient,
    (voice, language): (&str, Language),
    queue: &mpsc::Receiver<Sentence>,
    current: &AtomicU32,
    events: &impl Fn(VoiceEvent),
) {
    let mut first = true;
    let mut slow = 0;
    let mut speed = client.speed;
    let mut pace = Pace::default();
    let mut last_turn = None;
    for Sentence { turn, text } in queue {
        let wanted = || current.load(Ordering::Acquire) == turn;
        if wanted() {
            if last_turn.replace(turn) != Some(turn) {
                pace.silence();
            }
            let play = |pcm: Vec<u8>| {
                if !pcm.is_empty() && wanted() {
                    events(VoiceEvent::Sound { turn, pcm });
                }
            };
            let mut sentence = pace.sentence(speed);
            let made = client.speak(&text, voice, language, |pcm| {
                play(sentence.push(pcm, Instant::now()));
                wanted()
            });
            play(sentence.finish(Instant::now()));
            match made {
                // The first sentence also loads the rest of the model, and one that was stopped
                // early says little.
                Ok(made) if !std::mem::take(&mut first) && wanted() => {
                    speed = Some(made.speed());
                    slow = if made.speed() < SLOWEST_SPEED {
                        slow + 1
                    } else {
                        0
                    };
                    if slow >= MOST_SLOW {
                        return events(VoiceEvent::TooSlow);
                    }
                }
                Ok(_) => {}
                Err(VoiceError::TooSlow) => return events(VoiceEvent::TooSlow),
                Err(err) => return events(VoiceEvent::Failed(err.to_string())),
            }
        }
        events(VoiceEvent::Spoken { turn });
    }
}

#[cfg(test)]
mod tests;
