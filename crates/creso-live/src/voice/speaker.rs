//! Speaks sentences one after another on a thread of its own.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use super::{Passage, Speech, VoiceClient, VoiceError};
use crate::phrases::Language;

/// What the phone still has to play when the next sentences are made at the latest.
const RESERVE: Duration = Duration::from_secs(4);
/// Longest wait between two looks whether the turn goes on.
const LOOK: Duration = Duration::from_millis(50);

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
    joins: bool,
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

    /// Adds a sentence. One that `joins` may be spoken in one go with its neighbors that do, too.
    pub(crate) fn say(&self, turn: u32, text: String, joins: bool) {
        let _ = self.sentences.send(Sentence { turn, text, joins });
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
    let mut speech = Speech::new(client, voice);
    let mut last_turn = None;
    let mut next = None;
    while let Some(sentence) = next.take().or_else(|| queue.recv().ok()) {
        let turn = sentence.turn;
        let wanted = || current.load(Ordering::Acquire) == turn;
        let mut sentences = 1;
        let mut passage = None;
        if wanted() {
            if last_turn.replace(turn) != Some(turn) {
                speech.silence();
            }
            let (gathered, other) = gather(&sentence, &speech, queue, &wanted);
            sentences = gathered.sentences;
            passage = Some(gathered);
            next = other;
        }
        // The turn may have ended while the sentences were collected.
        if let Some(passage) = passage.filter(|_| wanted()) {
            let said = speech.say(&passage, Some(language), |pcm| {
                if !pcm.is_empty() && wanted() {
                    events(VoiceEvent::Sound { turn, pcm });
                }
                wanted()
            });
            match said {
                Ok(()) => {}
                Err(VoiceError::TooSlow) => return events(VoiceEvent::TooSlow),
                Err(err) => return events(VoiceEvent::Failed(err.to_string())),
            }
        }
        for _ in 0..sentences {
            events(VoiceEvent::Spoken { turn });
        }
    }
}

/// Collects what is spoken in one go with `first`, while the phone still has enough to play. Also
/// returns a sentence that came next but does not belong to it.
fn gather(
    first: &Sentence,
    speech: &Speech<'_>,
    queue: &mpsc::Receiver<Sentence>,
    wanted: &impl Fn() -> bool,
) -> (Passage, Option<Sentence>) {
    let mut passage = Passage::new(&first.text);
    if !first.joins || !speech.can_join() {
        return (passage, None);
    }
    let until = speech
        .plays_until()
        .and_then(|until| until.checked_sub(RESERVE));
    while wanted() {
        let left = until.map_or(Duration::ZERO, |until| {
            until.saturating_duration_since(Instant::now())
        });
        match queue.recv_timeout(left.min(LOOK)) {
            Ok(next) => {
                if !next.joins || next.turn != first.turn || !passage.add(&next.text) {
                    return (passage, Some(next));
                }
            }
            Err(RecvTimeoutError::Timeout) if !left.is_zero() => {}
            Err(_) => break,
        }
    }
    (passage, None)
}

#[cfg(test)]
mod tests;
