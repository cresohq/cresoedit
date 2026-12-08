//! Offline Whisper transcription of 16 kHz mono PCM.

use std::path::Path;
use std::sync::Once;

use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::SpeechError;
use crate::segments::{Segment, speech_text};
use crate::silence::is_silent;

static WHISPER_LOGS: Once = Once::new();

/// Language hint for Whisper (`None` = auto-detect).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpeechLanguage {
    /// Let Whisper detect the spoken language.
    #[default]
    Auto,
    /// Force German (`de`).
    German,
    /// Force English (`en`).
    English,
}

impl SpeechLanguage {
    const fn whisper_code(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::German => Some("de"),
            Self::English => Some("en"),
        }
    }

    /// Maps a BCP-47 locale from the dictation UI (`de-DE`, `en-US`, or system).
    #[must_use]
    pub fn from_locale(locale: Option<&str>) -> Self {
        match locale {
            Some(code) if code.starts_with("de") => Self::German,
            Some(code) if code.starts_with("en") => Self::English,
            _ => Self::Auto,
        }
    }
}

/// Transcribes interleaved signed 16-bit mono PCM at 16 kHz.
///
/// # Errors
/// Returns [`SpeechError::Transcribe`] when the model cannot be loaded or run.
pub fn transcribe_i16(
    model_path: &Path,
    samples: &[i16],
    language: SpeechLanguage,
) -> Result<String, SpeechError> {
    WHISPER_LOGS.call_once(|| {
        // Keep whisper.cpp from flooding stderr in the GUI process.
        whisper_rs::install_logging_hooks();
    });

    // Silent takes skip the model: Whisper would only hallucinate "you" there.
    if is_silent(samples) {
        return Ok(String::new());
    }

    let path = model_path
        .to_str()
        .ok_or_else(|| SpeechError::Transcribe("model path is not valid UTF-8".into()))?;

    let ctx = WhisperContext::new_with_params(path, WhisperContextParameters::default())
        .map_err(|err| SpeechError::Transcribe(err.to_string()))?;
    let mut state = ctx
        .create_state()
        .map_err(|err| SpeechError::Transcribe(err.to_string()))?;

    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_n_threads(num_threads());
    params.set_language(language.whisper_code());
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_single_segment(false);
    params.set_no_context(true);
    // Suppress the English-biased “thank you” / silence hallucinations on short clips.
    params.set_suppress_blank(true);
    params.set_suppress_nst(true);

    let audio: Vec<f32> = samples
        .iter()
        .map(|sample| f32::from(*sample) / 32768.0)
        .collect();

    state
        .full(params, &audio)
        .map_err(|err| SpeechError::Transcribe(err.to_string()))?;

    let segments = (0..state.full_n_segments())
        .filter_map(|index| state.get_segment(index))
        .map(|segment| {
            let text = segment
                .to_str_lossy()
                .map_err(|err| SpeechError::Transcribe(err.to_string()))?;
            Ok(Segment {
                text: text.into_owned(),
                no_speech_prob: segment.no_speech_probability(),
            })
        })
        .collect::<Result<Vec<_>, SpeechError>>()?;
    Ok(speech_text(&segments))
}

fn num_threads() -> i32 {
    std::thread::available_parallelism()
        .map_or(4, |n| i32::try_from(n.get().clamp(2, 8)).unwrap_or(4))
}

#[cfg(test)]
mod tests {
    use super::SpeechLanguage;

    #[test]
    fn locale_mapping() {
        assert_eq!(
            SpeechLanguage::from_locale(Some("de-DE")),
            SpeechLanguage::German
        );
        assert_eq!(
            SpeechLanguage::from_locale(Some("en-US")),
            SpeechLanguage::English
        );
        assert_eq!(SpeechLanguage::from_locale(None), SpeechLanguage::Auto);
    }
}
