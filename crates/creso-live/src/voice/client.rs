//! Requests to the voice program.

use std::io::Read as _;
use std::time::{Duration, Instant};

use creso_speech::VOICES;
use serde_json::{Value, json};

use super::VoiceError;
use super::extensions;
use super::numbers;
use super::passage::{LONGEST, Passage};
use super::pauses::{Next, Pauses};
use super::repetition::Repetition;
use super::tempo::{SharedTempo, Stretch, Tempo};
use crate::phrases::Language;
use crate::script::spoken_length;
use crate::speakable::has_number;

const READY_TIMEOUT: Duration = Duration::from_secs(2);
/// Longest wait for more sound of one sentence.
const READ_TIMEOUT: Duration = Duration::from_secs(20);
const CHUNK: usize = 8 * 1024;
/// Bytes of one second of sound: 24 kHz, 16 bit, mono.
const BYTES_PER_SEC: u64 = 48_000;

/// Sound frames of the model per second.
const MODEL_FRAMES: usize = 12;
/// Slow speech as [`spoken_length`] per second, to limit how long a sentence may get.
const SLOW_LENGTH: usize = 7;
/// Added for every sentence.
const SPARE_SECS: usize = 3;
/// Every passage is made on its own. The same start and little chance keep the intonation alike.
const SEED: u32 = 7;
/// The model's own default is 0.9.
const TEMPERATURE: f32 = 0.5;

struct Input<'a> {
    text: &'a str,
    sentences: usize,
    watch_numbers: bool,
}

/// Writing numbers out can make a list many times longer. Keep each request within
/// the usual passage size, splitting only between words.
fn part(text: &str) -> (&str, &str) {
    if let Some((at, _)) = text.char_indices().nth(LONGEST)
        && let Some(gap) = text.get(..at).and_then(|s| s.rfind(' '))
        && gap > 0
    {
        let (first, rest) = text.split_at(gap);
        return (first, rest.trim_start());
    }
    (text, "")
}

/// Talks to the voice program on this computer.
#[derive(Debug, Clone)]
pub(crate) struct VoiceClient {
    base: String,
    /// The name the program was started with.
    name: String,
    agent: ureq::Agent,
    /// Measured before the first call, see [`Generated::speed`]. `None` when nobody measured it.
    pub(super) speed: Option<f64>,
    /// How fast the user wants it to talk.
    pub(super) tempo: SharedTempo,
}

/// How long a sentence is and how long the model needed for it.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Generated {
    sound: Duration,
    took: Duration,
}

impl Generated {
    /// Seconds of sound per second of work; below 1 the voice stutters.
    pub(crate) fn speed(self) -> f64 {
        self.sound.as_secs_f64() / self.took.as_secs_f64().max(0.001)
    }
}

fn agent(read_timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        // Never through a proxy from the environment: it is this computer.
        .proxy(None)
        .timeout_connect(Some(READY_TIMEOUT))
        .timeout_recv_response(Some(read_timeout))
        .timeout_per_read(Some(read_timeout))
        .build()
        .into()
}

/// How long this many bytes of sound play.
pub(super) fn sound_length(bytes: usize) -> Duration {
    let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
    Duration::from_micros(bytes.saturating_mul(1_000_000) / BYTES_PER_SEC)
}

/// How many bytes play for `length`, in whole samples.
pub(super) fn sound_bytes(length: Duration) -> usize {
    let samples = length
        .as_micros()
        .saturating_mul(u128::from(BYTES_PER_SEC / 2))
        / 1_000_000;
    usize::try_from(samples)
        .unwrap_or(usize::MAX / 2)
        .saturating_mul(2)
}

impl VoiceClient {
    pub(crate) fn new(port: u16, name: String) -> Self {
        Self {
            base: format!("http://127.0.0.1:{port}"),
            name,
            agent: agent(READ_TIMEOUT),
            speed: None,
            tempo: SharedTempo::default(),
        }
    }

    /// The same voice, but one that lets a request wait for `read_timeout` is too slow.
    pub(super) fn with_read_timeout(&self, read_timeout: Duration) -> Self {
        Self {
            agent: agent(read_timeout),
            ..self.clone()
        }
    }

    /// Whether the program answers, and is the one that was started.
    pub(super) fn is_ready(&self) -> bool {
        let models: Option<Value> = self
            .agent
            .get(format!("{}/v1/models", self.base))
            .config()
            .timeout_global(Some(READY_TIMEOUT))
            .build()
            .call()
            .ok()
            .and_then(|mut answer| answer.body_mut().read_json().ok());
        models.is_some_and(|models| {
            models.pointer("/data/0/id").and_then(Value::as_str) == Some(self.name.as_str())
        })
    }

    /// Speaks `passage`, which is in `language` if that is known, at `tempo` and hands out the sound
    /// as it is made, until `play` returns `false`.
    pub(super) fn speak(
        &self,
        passage: &Passage,
        voice: &str,
        language: Option<Language>,
        tempo: Tempo,
        mut play: impl FnMut(Vec<u8>) -> bool,
    ) -> Result<Generated, VoiceError> {
        let watch_numbers = has_number(&passage.text);
        let with_extensions = extensions::rewrite(&passage.text, language);
        let text = numbers::rewrite(&with_extensions, language);
        let expanded = matches!(with_extensions, std::borrow::Cow::Owned(_))
            || matches!(text, std::borrow::Cow::Owned(_));
        let mut rest = text.as_ref();
        let mut total = Generated::default();
        let mut wanted = true;
        while wanted && !rest.is_empty() {
            let (text, next) = if expanded { part(rest) } else { (rest, "") };
            let input = Input {
                text,
                sentences: passage.sentences,
                watch_numbers,
            };
            let (made, repeated) = self.generate(input, (voice, language), tempo, None, |pcm| {
                wanted = play(pcm);
                wanted
            })?;
            total.sound += made.sound;
            total.took += made.took;
            if repeated {
                break;
            }
            rest = next;
        }
        Ok(total)
    }

    /// Speaks for nobody, for `limit` at most, to find out how fast the voice is.
    pub(super) fn measure(&self, text: &str, limit: Duration) -> Result<Generated, VoiceError> {
        let voice = VOICES.first().unwrap_or(&"");
        let voice = (*voice, Some(Language::English));
        self.generate(
            Input {
                text,
                sentences: 1,
                watch_numbers: false,
            },
            voice,
            Tempo::NORMAL,
            Some(limit),
            |_| true,
        )
        .map(|(made, _)| made)
    }

    fn generate(
        &self,
        Input {
            text,
            sentences,
            watch_numbers,
        }: Input<'_>,
        (voice, language): (&str, Option<Language>),
        tempo: Tempo,
        limit: Option<Duration>,
        mut play: impl FnMut(Vec<u8>) -> bool,
    ) -> Result<(Generated, bool), VoiceError> {
        let started = Instant::now();
        let longest = (spoken_length(text) / SLOW_LENGTH + SPARE_SECS * sentences) * MODEL_FRAMES;
        let mut request = json!({
            "input": text,
            "voice": voice,
            "response_format": "pcm",
            "max_new_tokens": longest,
            "seed": SEED,
            "temperature": TEMPERATURE,
            "subtalker_temperature": TEMPERATURE,
        });
        // Left to guess, the model reads short sentences as any language it knows.
        if let (Some(language), Some(request)) = (language, request.as_object_mut()) {
            request.insert(String::from("language"), json!(language.name()));
        }
        let mut answer = self
            .agent
            .post(format!("{}/v1/audio/speech", self.base))
            .send_json(request)
            .map_err(slow_or_broken)?;
        let mut reader = answer.body_mut().as_reader();
        let mut pauses = Pauses::new(tempo, sentences);
        let mut repetition = watch_numbers.then(Repetition::default);
        let mut repeated = false;
        let mut stretch = Stretch::new(tempo);
        let mut chunk = vec![0_u8; CHUNK].into_boxed_slice();
        let mut bytes = 0_usize;
        let mut took = Duration::ZERO;
        loop {
            let read = reader
                .read(&mut chunk)
                .map_err(|err| slow_or_broken(err.into()))?;
            let Some(sound) = chunk.get(..read).filter(|sound| !sound.is_empty()) else {
                took = started.elapsed();
                if let Next::Play(sound) = pauses.push(&stretch.finish())
                    && !sound.is_empty()
                {
                    play(sound);
                }
                break;
            };
            // The sound comes in pieces of several reads. One that arrives after the limit does
            // not count, nor does the wait for it.
            if limit.is_some_and(|limit| started.elapsed() > limit) {
                break;
            }
            bytes += read;
            took = started.elapsed();
            // Leaving the loop closes the connection, which stops the model.
            if repetition.as_mut().is_some_and(|check| check.push(sound)) {
                tracing::debug!("Voice repeating a number, moving on");
                repeated = true;
                break;
            }
            let Next::Play(sound) = pauses.push(&stretch.push(sound)) else {
                break;
            };
            if !sound.is_empty() && !play(sound) {
                break;
            }
        }
        Ok((
            Generated {
                sound: sound_length(bytes),
                took,
            },
            repeated,
        ))
    }
}

/// A voice that lets a request wait until the time is over is alive, but too slow.
fn slow_or_broken(err: ureq::Error) -> VoiceError {
    match err {
        // One that cannot even be reached is gone. Windows takes a while to say so.
        ureq::Error::Timeout(limit) if limit != ureq::Timeout::Connect => VoiceError::TooSlow,
        err => VoiceError::Request(Box::new(err)),
    }
}

#[cfg(test)]
mod tests;
