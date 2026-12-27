//! Requests to the voice program.

use std::io::Read as _;
use std::time::{Duration, Instant};

use creso_speech::VOICES;
use serde_json::{Value, json};

use super::VoiceError;
use super::pauses::{Next, Pauses};
use crate::phrases::Language;

const READY_TIMEOUT: Duration = Duration::from_secs(2);
/// Longest wait for more sound of one sentence.
const READ_TIMEOUT: Duration = Duration::from_secs(20);
const CHUNK: usize = 8 * 1024;
/// Bytes of one second of sound: 24 kHz, 16 bit, mono.
const BYTES_PER_SEC: u64 = 48_000;

/// Sound frames of the model per second.
const MODEL_FRAMES: usize = 12;
/// Slow speech in characters per second, to limit how long a sentence may get.
const SLOW_CHARS: usize = 7;
const SPARE_SECS: usize = 3;
/// Every sentence is made on its own. The same start and little chance keep the intonation alike.
const SEED: u32 = 7;
/// The model's own default is 0.9.
const TEMPERATURE: f32 = 0.5;

/// Talks to the voice program on this computer.
#[derive(Debug, Clone)]
pub(crate) struct VoiceClient {
    base: String,
    /// The name the program was started with.
    name: String,
    agent: ureq::Agent,
    /// Measured before the first call, see [`Generated::speed`]. `None` when nobody measured it.
    pub(super) speed: Option<f64>,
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

    /// Speaks `text`, which is in `language` if that is known, and hands out the sound as it is
    /// made, until `play` returns `false`.
    pub(crate) fn speak(
        &self,
        text: &str,
        voice: &str,
        language: Option<Language>,
        play: impl FnMut(Vec<u8>) -> bool,
    ) -> Result<Generated, VoiceError> {
        self.generate(text, (voice, language), None, play)
    }

    /// Speaks for nobody, for `limit` at most, to find out how fast the voice is.
    pub(super) fn measure(&self, text: &str, limit: Duration) -> Result<Generated, VoiceError> {
        let voice = VOICES.first().unwrap_or(&"");
        self.generate(text, (voice, Some(Language::English)), Some(limit), |_| {
            true
        })
    }

    fn generate(
        &self,
        text: &str,
        (voice, language): (&str, Option<Language>),
        limit: Option<Duration>,
        mut play: impl FnMut(Vec<u8>) -> bool,
    ) -> Result<Generated, VoiceError> {
        let started = Instant::now();
        let longest = (text.chars().count() / SLOW_CHARS + SPARE_SECS) * MODEL_FRAMES;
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
        let mut pauses = Pauses::default();
        let mut chunk = vec![0_u8; CHUNK].into_boxed_slice();
        let mut bytes = 0_usize;
        let mut took = Duration::ZERO;
        loop {
            let read = reader
                .read(&mut chunk)
                .map_err(|err| slow_or_broken(err.into()))?;
            let Some(sound) = chunk.get(..read).filter(|sound| !sound.is_empty()) else {
                took = started.elapsed();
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
            let Next::Play(sound) = pauses.push(sound) else {
                break;
            };
            if !sound.is_empty() && !play(sound) {
                break;
            }
        }
        Ok(Generated {
            sound: sound_length(bytes),
            took,
        })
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
mod tests {
    use std::time::Duration;

    use serde_json::{Value, json};

    use super::{Generated, VoiceClient};
    use crate::phrases::Language;
    use crate::voice::VoiceError;
    use crate::voice::test_server::VoiceServer;

    type Failure = Box<dyn std::error::Error>;

    #[test]
    fn only_the_program_that_was_started_counts_as_ready() -> std::io::Result<()> {
        let server = VoiceServer::start("me", 1000)?;
        assert!(VoiceClient::new(server.port, String::from("me")).is_ready());
        assert!(!VoiceClient::new(server.port, String::from("other")).is_ready());
        Ok(())
    }

    #[test]
    fn sound_arrives_and_can_be_stopped() -> Result<(), Box<dyn std::error::Error>> {
        let server = VoiceServer::start("me", 48_000)?;
        let client = VoiceClient::new(server.port, String::from("me"));
        let mut played = 0;
        let made = client.speak("Hallo", "serena", Some(Language::German), |sound| {
            played += sound.len();
            true
        })?;
        assert_eq!(played, 48_000);
        assert_eq!(made.sound, Duration::from_secs(1));
        let mut calls = 0;
        client.speak("Hallo", "serena", None, |_| {
            calls += 1;
            false
        })?;
        assert_eq!(calls, 1);
        let requests = server.requests();
        let request: Value = serde_json::from_str(requests.first().ok_or("no request")?)?;
        assert_eq!(request.get("voice"), Some(&json!("serena")));
        assert_eq!(request.get("language"), Some(&json!("German")));
        assert_eq!(request.get("max_new_tokens"), Some(&json!(36)));
        assert_eq!(request.get("seed"), Some(&json!(7)));
        assert_eq!(request.get("temperature"), Some(&json!(0.5)));
        assert_eq!(request.get("subtalker_temperature"), Some(&json!(0.5)));
        let request: Value = serde_json::from_str(requests.get(1).ok_or("no request")?)?;
        assert_eq!(request.get("language"), None);
        Ok(())
    }

    #[test]
    fn a_limited_measurement_counts_whole_pieces_only() -> Result<(), Failure> {
        // Pieces of 100 ms every 80 ms or a little later.
        let server = VoiceServer::start_slow("me", 48_000, Duration::from_millis(80))?;
        let client = VoiceClient::new(server.port, String::from("me"));
        let made = client.measure("Hallo", Duration::from_millis(300))?;
        assert!(made.took <= Duration::from_millis(300), "{made:?}");
        assert!(made.sound >= Duration::from_millis(100), "{made:?}");
        assert!(made.sound <= Duration::from_millis(300), "{made:?}");
        Ok(())
    }

    #[test]
    fn a_voice_that_does_not_get_ready_with_a_sentence_is_too_slow() -> Result<(), Failure> {
        let server = VoiceServer::start_slow("me", 9600, Duration::from_millis(900))?;
        let mut client = VoiceClient::new(server.port, String::from("me"));
        client.agent = super::agent(Duration::from_millis(200));
        let made = client.speak("Hallo", "serena", Some(Language::German), |_| true);
        assert!(matches!(made, Err(VoiceError::TooSlow)), "{made:?}");
        drop(server);
        client.base = String::from("http://127.0.0.1:1");
        let made = client.speak("Hallo", "serena", Some(Language::German), |_| true);
        assert!(matches!(made, Err(VoiceError::Request(_))), "{made:?}");
        Ok(())
    }

    #[test]
    fn speed_compares_sound_with_work() {
        let made = Generated {
            sound: Duration::from_secs(3),
            took: Duration::from_secs(2),
        };
        assert!((made.speed() - 1.5).abs() < 0.001);
    }
}
