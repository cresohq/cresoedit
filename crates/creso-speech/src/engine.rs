//! A loaded Whisper model: in this process, or on a graphics card in a program of its own.

use std::path::Path;
use std::sync::Once;

use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState,
};

use crate::SpeechError;
use crate::gpu::GpuWhisper;
use crate::segments::Segment;

static WHISPER_LOGS: Once = Once::new();

/// Candidates Whisper keeps per step. Beam search is noticeably more accurate
/// than greedy decoding, and the decoder is a small part of the work next to
/// the encoder, which runs on 30 s of audio for every take.
const BEAM_SIZE: i32 = 5;

#[derive(Debug)]
pub(crate) enum Engine {
    /// The decoding state; it keeps the model alive. Uses Metal on a Mac, else the processor.
    Here(WhisperState),
    GraphicsCard(GpuWhisper),
}

impl Engine {
    /// Loads the model into this process.
    pub(crate) fn load(model: &Path) -> Result<Self, SpeechError> {
        WHISPER_LOGS.call_once(|| {
            // Keep whisper.cpp from flooding stderr in the GUI process.
            whisper_rs::install_logging_hooks();
        });
        let path = model
            .to_str()
            .ok_or_else(|| SpeechError::Transcribe("model path is not valid UTF-8".into()))?;
        let context = WhisperContext::new_with_params(path, WhisperContextParameters::default())
            .map_err(transcribe_error)?;
        context
            .create_state()
            .map(Self::Here)
            .map_err(transcribe_error)
    }

    pub(crate) const fn is_on_graphics_card(&self) -> bool {
        matches!(self, Self::GraphicsCard(_))
    }

    /// The most likely language with its probability, and the probability of `named`.
    pub(crate) fn detect(
        &mut self,
        samples: &[i16],
        named: Option<&str>,
    ) -> Result<((&'static str, f32), Option<f32>), SpeechError> {
        let state = match self {
            Self::GraphicsCard(whisper) => {
                let found = whisper.detect(samples, named).map_err(transcribe_error)?;
                let code = whisper_rs::get_lang_id(&found.code)
                    .and_then(whisper_rs::get_lang_str)
                    .ok_or_else(|| unknown_language(&found.code))?;
                return Ok(((code, found.probability), named.map(|_| found.named)));
            }
            Self::Here(state) => state,
        };
        let threads = usize::try_from(num_threads()).unwrap_or(4);
        state
            .pcm_to_mel(&to_float(samples), threads)
            .map_err(transcribe_error)?;
        let (id, probabilities) = state.lang_detect(0, threads).map_err(transcribe_error)?;
        let probability = |id: i32| {
            usize::try_from(id)
                .ok()
                .and_then(|index| probabilities.get(index).copied())
        };
        let code = whisper_rs::get_lang_str(id).ok_or_else(|| unknown_language(id))?;
        let named = named
            .and_then(whisper_rs::get_lang_id)
            .and_then(probability);
        Ok(((code, probability(id).unwrap_or(0.0)), named))
    }

    /// Writes down `samples`, spoken in the language `code`.
    pub(crate) fn write_down(
        &mut self,
        samples: &[i16],
        code: &str,
        prompt: &str,
    ) -> Result<Vec<Segment>, SpeechError> {
        let state = match self {
            Self::GraphicsCard(whisper) => {
                return whisper
                    .write_down(samples, code, prompt)
                    .map_err(transcribe_error);
            }
            Self::Here(state) => state,
        };
        // `scripts/whisper/main.cpp` sets the same for the graphics card.
        let mut params = FullParams::new(SamplingStrategy::BeamSearch {
            beam_size: BEAM_SIZE,
            patience: -1.0,
        });
        params.set_n_threads(num_threads());
        params.set_language(Some(code));
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_single_segment(false);
        params.set_no_context(true);
        params.set_initial_prompt(prompt);
        // Suppress the English-biased “thank you” / silence hallucinations on short clips.
        params.set_suppress_blank(true);
        params.set_suppress_nst(true);

        state
            .full(params, &to_float(samples))
            .map_err(transcribe_error)?;
        state
            .as_iter()
            .map(|segment| {
                Ok(Segment {
                    text: segment
                        .to_str_lossy()
                        .map_err(transcribe_error)?
                        .into_owned(),
                    no_speech_prob: segment.no_speech_probability(),
                })
            })
            .collect()
    }
}

fn to_float(samples: &[i16]) -> Vec<f32> {
    samples
        .iter()
        .map(|sample| f32::from(*sample) / 32768.0)
        .collect()
}

fn unknown_language(language: impl std::fmt::Display) -> SpeechError {
    SpeechError::Transcribe(format!("unknown language {language}"))
}

fn transcribe_error(err: impl std::fmt::Display) -> SpeechError {
    SpeechError::Transcribe(err.to_string())
}

fn num_threads() -> i32 {
    std::thread::available_parallelism()
        .map_or(4, |n| i32::try_from(n.get().clamp(2, 8)).unwrap_or(4))
}
