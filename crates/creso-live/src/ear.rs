//! Writes down what the user said with the Whisper model of the computer. It is more accurate than
//! the speech recognition of most phones, whose text is used when this one fails or takes too long.

#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use creso_speech::{SpeechLanguage, Transcriber};
use tracing::{debug, warn};

use crate::phrases::Language;
use crate::session::Input;

/// Samples per second of the sound the phone sends.
const SAMPLE_RATE: usize = 16_000;
/// Longest recording that is kept (16-bit samples). The phone's text is used for a longer one.
const MOST_BYTES: usize = SAMPLE_RATE * 2 * 60 * 5;
/// How long a short sentence may take before the phone's text is used.
const LIMIT: Duration = Duration::from_secs(6);
/// Sentences in a row that took too long before the rest of the call does without.
const MOST_MISSES: u32 = 2;
/// How long the model stays in memory after a call.
const IDLE_UNLOAD: Duration = Duration::from_mins(5);

/// The model that writes down what the user says.
#[derive(Debug, Clone)]
pub struct SpeechModel {
    /// Shared with dictation, so the model is in memory only once.
    pub transcriber: Arc<Transcriber>,
    /// Words it should expect.
    pub vocabulary: Arc<[String]>,
}

/// Turns samples into text. Every method may block.
pub(crate) trait Recognize: Send {
    /// Gets ready, so the first sentence does not have to wait.
    fn prepare(&self);
    fn recognize(&self, samples: &[i16]) -> Result<String, String>;
    /// The call is over.
    fn release(&self);
}

/// A [`SpeechModel`] for the language of one call.
pub(crate) struct Whisper {
    model: SpeechModel,
    language: SpeechLanguage,
}

impl Whisper {
    pub(crate) fn new(model: SpeechModel, tag: &str) -> Self {
        Self {
            model,
            // A language the voice does not speak is detected.
            language: Language::known(tag).map_or(SpeechLanguage::Auto, |language| {
                SpeechLanguage::Code(language.code())
            }),
        }
    }
}

impl Recognize for Whisper {
    fn prepare(&self) {
        if let Err(err) = self.model.transcriber.preload() {
            warn!(%err, "Could not load the Whisper model for a Live call");
        }
    }

    fn recognize(&self, samples: &[i16]) -> Result<String, String> {
        self.model
            .transcriber
            .transcribe(samples, self.language, &self.model.vocabulary)
            .map_err(|err| err.to_string())
    }

    fn release(&self) {
        let uses = self.model.transcriber.uses();
        thread::sleep(IDLE_UNLOAD);
        self.model.transcriber.unload_if_unused_since(uses);
    }
}

struct Job {
    line: u32,
    samples: Vec<i16>,
    since: Instant,
    limit: Duration,
}

/// Collects the sound of one sentence at a time and has it written down on a thread of its own,
/// which reports with [`Input::Understood`]. The thread ends after this is dropped.
pub(crate) struct Ear {
    jobs: Sender<Job>,
    sound: Vec<u8>,
    is_too_long: bool,
    misses: Arc<AtomicU32>,
}

impl fmt::Debug for Ear {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ear")
            .field("bytes", &self.sound.len())
            .finish_non_exhaustive()
    }
}

impl Ear {
    pub(crate) fn start(
        recognizer: Box<dyn Recognize>,
        inputs: Sender<Input>,
    ) -> std::io::Result<Self> {
        let (jobs, received) = channel::<Job>();
        let misses = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&misses);
        thread::Builder::new()
            .name(String::from("creso-live-ear"))
            .spawn(move || {
                recognizer.prepare();
                for job in received {
                    let text = match recognizer.recognize(&job.samples) {
                        Ok(text) => Some(text),
                        Err(err) => {
                            warn!(%err, "Could not write down a sentence of a Live call");
                            None
                        }
                    };
                    let took = job.since.elapsed();
                    debug!(?took, "Wrote down a sentence of a Live call");
                    if text.is_some() && took <= job.limit {
                        counter.store(0, Ordering::Release);
                    } else if counter.fetch_add(1, Ordering::AcqRel) + 1 == MOST_MISSES {
                        warn!(?took, "This Live call goes on with the text of the phone");
                    }
                    let line = job.line;
                    if inputs.send(Input::Understood { line, text }).is_err() {
                        break;
                    }
                }
                // Kept for the next call or dictation, but not forever.
                drop(inputs);
                recognizer.release();
            })?;
        Ok(Self {
            jobs,
            sound: Vec::new(),
            is_too_long: false,
            misses,
        })
    }

    /// More sound of the sentence the user is saying.
    pub(crate) fn add(&mut self, pcm: &[u8]) {
        if self.sound.len() + pcm.len() > MOST_BYTES {
            self.is_too_long = true;
            self.sound = Vec::new();
        }
        if !self.is_too_long {
            self.sound.extend_from_slice(pcm);
        }
    }

    /// Forgets the sentence.
    pub(crate) fn clear(&mut self) {
        self.sound = Vec::new();
        self.is_too_long = false;
    }

    /// Takes the finished sentence, unless its sound is of no use.
    pub(crate) fn take(&mut self) -> Option<Recording> {
        let sound = std::mem::take(&mut self.sound);
        self.clear();
        if sound.is_empty() || self.misses.load(Ordering::Acquire) >= MOST_MISSES {
            return None;
        }
        let samples: Vec<i16> = sound
            .as_chunks()
            .0
            .iter()
            .map(|bytes| i16::from_le_bytes(*bytes))
            .collect();
        Some(Recording(samples))
    }

    /// Has `recording` written down as the line `line`.
    pub(crate) fn write_down(&self, line: u32, recording: Recording) {
        let limit = recording.limit();
        // Without the thread, the call uses the phone's text after the limit.
        let _ = self.jobs.send(Job {
            line,
            samples: recording.0,
            since: Instant::now(),
            limit,
        });
    }
}

/// The samples of one sentence.
pub(crate) struct Recording(Vec<i16>);

impl Recording {
    /// How long writing it down may take.
    pub(crate) fn limit(&self) -> Duration {
        let millis = self.0.len() / (SAMPLE_RATE / 1000);
        LIMIT + Duration::from_millis(u64::try_from(millis / 2).unwrap_or(0))
    }
}
