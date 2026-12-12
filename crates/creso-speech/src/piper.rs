//! Runs a Piper VITS voice (ONNX) on espeak-ng phonemes.
//!
//! Replaces `piper-rs`, whose phonemization lost what the voices were trained
//! on: clause punctuation, the spacing between clauses, multi-codepoint tokens
//! such as `aɪ`, the decomposed `ç`, and the pad after BOS.

pub(crate) mod clauses;
mod espeak_data;
mod ids;
mod phonemize;

use std::fs;
use std::path::Path;

use ort::session::Session;
use ort::value::Tensor;

use crate::download::SpeechError;
use clauses::Clause;
use ids::PhonemeIds;
use phonemize::phonemize_sentence;

/// A loaded Piper voice: ONNX session plus the parts of its JSON config we use.
pub(crate) struct PiperVoice {
    session: Session,
    ids: PhonemeIds,
    espeak_voice: String,
    sample_rate: u32,
    /// `noise_scale`, `length_scale`, `noise_w` in the order the model expects.
    scales: [f32; 3],
    multi_speaker: bool,
}

impl std::fmt::Debug for PiperVoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PiperVoice")
            .field("espeak_voice", &self.espeak_voice)
            .field("sample_rate", &self.sample_rate)
            .finish_non_exhaustive()
    }
}

impl PiperVoice {
    /// Loads the ONNX weights and the voice's `.onnx.json` config.
    pub(crate) fn load(onnx: &Path, json: &Path) -> Result<Self, SpeechError> {
        let raw = fs::read_to_string(json)?;
        let config: serde_json::Value = serde_json::from_str(&raw)
            .map_err(|err| SpeechError::Synthesize(format!("invalid Piper config JSON: {err}")))?;
        let ids = PhonemeIds::from_config(&config)?;
        let espeak_voice = config
            .pointer("/espeak/voice")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                SpeechError::Synthesize(String::from("voice config lacks espeak.voice"))
            })?
            .to_owned();
        let sample_rate = config
            .pointer("/audio/sample_rate")
            .and_then(serde_json::Value::as_u64)
            .and_then(|rate| u32::try_from(rate).ok())
            .filter(|&rate| rate > 0)
            .ok_or_else(|| {
                SpeechError::Synthesize(String::from("voice config lacks a sample rate"))
            })?;
        let scale = |key: &str, default: f32| {
            config
                .pointer(&format!("/inference/{key}"))
                .and_then(serde_json::Value::as_f64)
                .map_or(default, to_f32)
        };
        let scales = [
            scale("noise_scale", 0.667),
            scale("length_scale", 1.0),
            scale("noise_w", 0.8),
        ];
        let multi_speaker = config
            .get("num_speakers")
            .and_then(serde_json::Value::as_u64)
            .is_some_and(|n| n > 1);

        let session = Session::builder()
            .and_then(|mut builder| builder.commit_from_file(onnx))
            .map_err(|err| {
                SpeechError::Synthesize(format!("failed to load `{}`: {err}", onnx.display()))
            })?;
        Ok(Self {
            session,
            ids,
            espeak_voice,
            sample_rate,
            scales,
            multi_speaker,
        })
    }

    pub(crate) const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Synthesizes one sentence to raw (unnormalized) mono samples.
    pub(crate) fn synthesize_sentence(
        &mut self,
        clauses: &[Clause],
    ) -> Result<Vec<f32>, SpeechError> {
        let phonemes = phonemize_sentence(clauses, &self.espeak_voice)?;
        if phonemes.is_empty() {
            return Ok(Vec::new());
        }
        let ids = self.ids.encode(&phonemes);
        self.infer(ids)
    }

    fn infer(&mut self, ids: Vec<i64>) -> Result<Vec<f32>, SpeechError> {
        let len = ids.len();
        let len_i64 = i64::try_from(len)
            .map_err(|_| SpeechError::Synthesize(String::from("sentence too long")))?;
        let input = Tensor::<i64>::from_array(([1, len], ids)).map_err(inference_error)?;
        let lengths = Tensor::<i64>::from_array(([1], vec![len_i64])).map_err(inference_error)?;
        let scales =
            Tensor::<f32>::from_array(([3], self.scales.to_vec())).map_err(inference_error)?;
        let outputs = if self.multi_speaker {
            let speaker = Tensor::<i64>::from_array(([1], vec![0_i64])).map_err(inference_error)?;
            self.session
                .run(ort::inputs![input, lengths, scales, speaker])
        } else {
            self.session.run(ort::inputs![input, lengths, scales])
        }
        .map_err(inference_error)?;
        let audio = outputs
            .values()
            .next()
            .ok_or_else(|| SpeechError::Synthesize(String::from("voice produced no output")))?;
        let (_, samples) = audio.try_extract_tensor::<f32>().map_err(inference_error)?;
        Ok(samples.to_vec())
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "`map_err` adapter receives the error by value"
)]
fn inference_error(err: ort::Error) -> SpeechError {
    SpeechError::Synthesize(format!("Piper inference failed: {err}"))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "inference scales are small decimals from the voice config"
)]
const fn to_f32(value: f64) -> f32 {
    value as f32
}
