//! Speaks sentences one after another on a thread of its own.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread;

use super::{VoiceClient, VoiceError};
use crate::phrases::Language;

/// Slower than this, the voice stutters.
const SLOWEST_SPEED: f64 = 1.05;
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
    for Sentence { turn, text } in queue {
        let wanted = || current.load(Ordering::Acquire) == turn;
        if wanted() {
            let made = client.speak(&text, voice, language, |pcm| {
                if wanted() {
                    events(VoiceEvent::Sound { turn, pcm });
                }
                wanted()
            });
            match made {
                // The first sentence also loads the rest of the model, and one that was stopped
                // early says little.
                Ok(made) if !std::mem::take(&mut first) && wanted() => {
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
                Err(err) => return events(VoiceEvent::Failed(err.to_string())),
            }
        }
        events(VoiceEvent::Spoken { turn });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::{Speaker, VoiceEvent};
    use crate::phrases::Language;
    use crate::voice::test_server::VoiceServer;
    use crate::voice::{VoiceClient, VoiceError};

    type Failure = Box<dyn std::error::Error>;
    const WAIT: Duration = Duration::from_secs(10);

    #[test]
    fn sentences_are_spoken_in_order_and_old_ones_skipped() -> Result<(), Failure> {
        let server = VoiceServer::start("me", 960)?;
        let client = VoiceClient::new(server.port, String::from("me"));
        let (events, seen) = mpsc::channel();
        let speaker = Speaker::new(
            String::from("serena"),
            Language::German,
            move || Ok(client),
            move |event| {
                let _ = events.send(event);
            },
        )?;
        assert_eq!(seen.recv_timeout(WAIT)?, VoiceEvent::Ready);
        speaker.begin(2);
        speaker.say(1, String::from("Old"));
        speaker.say(2, String::from("New"));
        assert_eq!(seen.recv_timeout(WAIT)?, VoiceEvent::Spoken { turn: 1 });
        assert!(matches!(
            seen.recv_timeout(WAIT)?,
            VoiceEvent::Sound { turn: 2, .. }
        ));
        assert_eq!(seen.recv_timeout(WAIT)?, VoiceEvent::Spoken { turn: 2 });
        assert_eq!(server.requests().len(), 1);
        Ok(())
    }

    #[test]
    fn a_voice_that_does_not_start_is_reported() -> Result<(), Failure> {
        let (events, seen) = mpsc::channel();
        let _speaker = Speaker::new(
            String::from("serena"),
            Language::German,
            || Err(VoiceError::NotReady),
            move |event| {
                let _ = events.send(event);
            },
        )?;
        assert!(matches!(seen.recv_timeout(WAIT)?, VoiceEvent::Failed(_)));
        Ok(())
    }
}
