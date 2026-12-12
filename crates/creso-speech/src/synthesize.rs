//! Offline Piper neural TTS synthesis to mono f32 PCM.

use std::fs;

use crate::download::SpeechError;
use crate::piper::PiperVoice;
use crate::piper::clauses::split_sentences;
use crate::speakable::prepare_speakable_text;
use crate::tts_download::{tts_json_path, tts_onnx_path};
use crate::tts_models::{TtsModelSpec, tts_model_spec};

/// Sample rate reported for empty output (Piper medium voices use it too).
const FALLBACK_SAMPLE_RATE: u32 = 22_050;
/// Pause between sentences, in seconds (Piper's default sentence silence).
const SENTENCE_SILENCE_SECS: f32 = 0.2;
/// Peak level each sentence is scaled to; headroom keeps resampling from clipping.
const TARGET_PEAK: f32 = 0.9;

/// Synthesized mono PCM ready for playback.
#[derive(Debug, Clone)]
pub struct TtsAudio {
    /// Interleaved mono samples in `[-1.0, 1.0]`.
    pub samples: Vec<f32>,
    /// Sample rate in Hz (typically `22_050` for Piper medium voices).
    pub sample_rate: u32,
}

/// Turns an agent reply (Markdown) into mono PCM using an installed Piper voice.
///
/// # Errors
/// Returns [`SpeechError`] when the voice is missing, unknown, or synthesis fails.
pub fn synthesize_text(model_id: &str, text: &str) -> Result<TtsAudio, SpeechError> {
    let Some(spec) = tts_model_spec(model_id) else {
        return Err(SpeechError::UnknownModel(model_id.to_owned()));
    };
    synthesize_with_spec(spec, text)
}

/// Same as [`synthesize_text`] with an already-resolved catalog entry.
///
/// # Errors
/// Returns [`SpeechError`] when the voice files are missing or Piper fails.
pub(crate) fn synthesize_with_spec(
    spec: &TtsModelSpec,
    text: &str,
) -> Result<TtsAudio, SpeechError> {
    let speakable = prepare_speakable_text(text, spec.language);
    let sentences = split_sentences(&speakable);
    if sentences.is_empty() {
        return Ok(TtsAudio {
            samples: Vec::new(),
            sample_rate: FALLBACK_SAMPLE_RATE,
        });
    }

    let onnx = tts_onnx_path(spec);
    let json = tts_json_path(spec);
    if !onnx.is_file() || !json.is_file() {
        return Err(SpeechError::Synthesize(format!(
            "TTS voice `{}` is not installed",
            spec.id
        )));
    }
    // Older builds wrote a stripped copy of the config next to the voice; it is unused now.
    let _ = fs::remove_file(json.with_extension("piper.json"));

    let mut voice = PiperVoice::load(&onnx, &json)?;
    let sample_rate = voice.sample_rate();
    let silence = silence_samples(sample_rate);
    let mut samples = Vec::new();
    for sentence in &sentences {
        let mut audio = voice.synthesize_sentence(sentence)?;
        if audio.is_empty() {
            continue;
        }
        normalize_peak(&mut audio, TARGET_PEAK);
        if !samples.is_empty() {
            samples.extend(std::iter::repeat_n(0.0_f32, silence));
        }
        samples.extend(audio);
    }

    Ok(TtsAudio {
        samples,
        sample_rate,
    })
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "sample rates are small positive integers"
)]
fn silence_samples(sample_rate: u32) -> usize {
    (sample_rate as f32 * SENTENCE_SILENCE_SECS) as usize
}

/// Scales `audio` so its loudest sample reaches `peak`, as Piper does per sentence.
///
/// Raw VITS output varies in level from voice to voice and sentence to sentence;
/// near-silent output is left alone instead of amplifying noise.
fn normalize_peak(audio: &mut [f32], peak: f32) {
    let max = audio.iter().fold(0.0_f32, |max, s| max.max(s.abs()));
    if max < 1e-4 {
        return;
    }
    let gain = peak / max;
    for sample in audio {
        *sample = (*sample * gain).clamp(-1.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::{normalize_peak, silence_samples};

    #[test]
    fn normalizes_quiet_and_loud_sentences_to_the_same_peak() {
        let mut quiet = vec![0.1, -0.3, 0.2];
        normalize_peak(&mut quiet, 0.9);
        assert!(quiet.iter().all(|s| s.abs() <= 0.9 + f32::EPSILON));
        assert!(quiet.iter().any(|s| (s.abs() - 0.9).abs() < 1e-6));

        let mut loud = vec![1.8, -0.9];
        normalize_peak(&mut loud, 0.9);
        assert!((loud.first().copied().unwrap_or(0.0) - 0.9).abs() < 1e-6);
    }

    #[test]
    fn leaves_silence_alone() {
        let mut silent = vec![0.0, 0.000_01];
        normalize_peak(&mut silent, 0.9);
        assert_eq!(silent, vec![0.0, 0.000_01]);
    }

    #[test]
    fn sentence_silence_scales_with_the_rate() {
        assert_eq!(silence_samples(22_050), 4_410);
        assert_eq!(silence_samples(16_000), 3_200);
    }
}
