//! Requests to the voice program.

use std::io::Read as _;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::VoiceError;
use super::pauses::{Next, Pauses};
use crate::phrases::Language;

const READY_TIMEOUT: Duration = Duration::from_secs(2);
/// Longest wait for more sound of one sentence.
const READ_TIMEOUT: Duration = Duration::from_secs(20);
const CHUNK: usize = 8 * 1024;
/// Bytes of one second of sound: 24 kHz, 16 bit, mono.
const BYTES_PER_SEC: f64 = 48_000.0;

/// Sound frames of the model per second.
const MODEL_FRAMES: usize = 12;
/// Slow speech in characters per second, to limit how long a sentence may get.
const SLOW_CHARS: usize = 7;
const SPARE_SECS: usize = 3;

/// Talks to the voice program on this computer.
#[derive(Debug, Clone)]
pub(crate) struct VoiceClient {
    base: String,
    /// The name the program was started with.
    name: String,
    agent: ureq::Agent,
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

impl VoiceClient {
    pub(crate) fn new(port: u16, name: String) -> Self {
        let agent = ureq::Agent::config_builder()
            // Never through a proxy from the environment: it is this computer.
            .proxy(None)
            .timeout_connect(Some(READY_TIMEOUT))
            .timeout_recv_response(Some(READ_TIMEOUT))
            .timeout_per_read(Some(READ_TIMEOUT))
            .build()
            .into();
        Self {
            base: format!("http://127.0.0.1:{port}"),
            name,
            agent,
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

    /// Speaks `text`, which is in `language`, and hands out the sound as it is made, until `play` returns `false`.
    pub(crate) fn speak(
        &self,
        text: &str,
        voice: &str,
        language: Language,
        mut play: impl FnMut(Vec<u8>) -> bool,
    ) -> Result<Generated, VoiceError> {
        let started = Instant::now();
        let longest = (text.chars().count() / SLOW_CHARS + SPARE_SECS) * MODEL_FRAMES;
        let mut answer = self
            .agent
            .post(format!("{}/v1/audio/speech", self.base))
            .send_json(json!({
                "input": text,
                "voice": voice,
                // Left to guess, the model reads short sentences as any language it knows.
                "language": language.name(),
                "response_format": "pcm",
                "max_new_tokens": longest,
            }))
            .map_err(Box::new)?;
        let mut reader = answer.body_mut().as_reader();
        let mut pauses = Pauses::default();
        let mut chunk = vec![0_u8; CHUNK].into_boxed_slice();
        let mut bytes = 0_u32;
        loop {
            let read = reader.read(&mut chunk)?;
            let Some(sound) = chunk.get(..read).filter(|sound| !sound.is_empty()) else {
                break;
            };
            bytes = bytes.saturating_add(u32::try_from(read).unwrap_or(u32::MAX));
            // Leaving the loop closes the connection, which stops the model.
            let Next::Play(sound) = pauses.push(sound) else {
                break;
            };
            if !sound.is_empty() && !play(sound) {
                break;
            }
        }
        Ok(Generated {
            sound: Duration::from_secs_f64(f64::from(bytes) / BYTES_PER_SEC),
            took: started.elapsed(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::{Value, json};

    use super::{Generated, VoiceClient};
    use crate::phrases::Language;
    use crate::voice::test_server::VoiceServer;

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
        let made = client.speak("Hallo", "serena", Language::German, |sound| {
            played += sound.len();
            true
        })?;
        assert_eq!(played, 48_000);
        assert_eq!(made.sound, Duration::from_secs(1));
        let mut calls = 0;
        client.speak("Hallo", "serena", Language::German, |_| {
            calls += 1;
            false
        })?;
        assert_eq!(calls, 1);
        let requests = server.requests();
        let request: Value = serde_json::from_str(requests.first().ok_or("no request")?)?;
        assert_eq!(request.get("voice"), Some(&json!("serena")));
        assert_eq!(request.get("language"), Some(&json!("German")));
        assert_eq!(request.get("max_new_tokens"), Some(&json!(36)));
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
