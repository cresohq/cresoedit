//! Offline Whisper transcription of 16 kHz mono PCM.
//!
//! A [`Transcriber`] loads its model on first use and keeps it between takes,
//! so only the first dictation pays for loading it. The host unloads it again
//! after a quiet spell with [`Transcriber::unload_if_unused_since`].

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, Once, OnceLock, PoisonError};

use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState,
};

use crate::SpeechError;
use crate::language::{self, primary_subtag};
use crate::prompt::initial_prompt;
use crate::segments::{Segment, speech_text};
use crate::silence::is_silent;

static WHISPER_LOGS: Once = Once::new();

/// Candidates Whisper keeps per step. Beam search is noticeably more accurate
/// than greedy decoding, and the decoder is a small part of the work next to
/// the encoder, which runs on 30 s of audio for every take.
const BEAM_SIZE: i32 = 5;

/// Language hint for Whisper (`Auto` = detect it).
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

/// Whisper with one model, loaded on first use and kept until unloaded.
///
/// Every method blocks: call them off the UI thread.
#[derive(Debug)]
pub struct Transcriber {
    model_path: PathBuf,
    inner: Mutex<Inner>,
    /// Counts preloads and transcriptions, for [`Self::unload_if_unused_since`].
    uses: AtomicU64,
}

#[derive(Debug, Default)]
struct Inner {
    /// The loaded model's decoding state; it keeps the model alive.
    state: Option<WhisperState>,
    /// The language of the last clearly detected take.
    recent_language: Option<&'static str>,
}

impl Transcriber {
    /// A transcriber for the GGML model at `model_path`. Loads nothing yet.
    #[must_use]
    pub fn new(model_path: PathBuf) -> Self {
        Self {
            model_path,
            inner: Mutex::new(Inner::default()),
            uses: AtomicU64::new(0),
        }
    }

    /// The model file this transcriber loads.
    #[must_use]
    pub fn model_path(&self) -> &Path {
        &self.model_path
    }

    /// How often the model was asked for so far.
    #[must_use]
    pub fn uses(&self) -> u64 {
        self.uses.load(Ordering::Acquire)
    }

    /// Whether the model is in memory.
    #[must_use]
    pub fn is_loaded(&self) -> bool {
        self.lock().state.is_some()
    }

    /// Loads the model now, so the next [`Self::transcribe`] starts at once.
    ///
    /// # Errors
    /// Returns [`SpeechError::Transcribe`] when the model cannot be loaded.
    pub fn preload(&self) -> Result<(), SpeechError> {
        self.uses.fetch_add(1, Ordering::AcqRel);
        let mut inner = self.lock();
        self.loaded_state(&mut inner).map(|_| ())
    }

    /// Frees the model unless it was used after [`Self::uses`] returned
    /// `uses`. Returns whether it was unloaded.
    pub fn unload_if_unused_since(&self, uses: u64) -> bool {
        let mut inner = self.lock();
        if self.uses() != uses || inner.state.is_none() {
            return false;
        }
        inner.state = None;
        true
    }

    /// Transcribes interleaved signed 16-bit mono PCM at 16 kHz.
    ///
    /// `vocabulary` lists words Whisper should expect (names, technical
    /// terms). With [`SpeechLanguage::Auto`], a close call between languages
    /// goes to the speaker's recent language, or to the system language.
    ///
    /// # Errors
    /// Returns [`SpeechError::Transcribe`] when the model cannot be loaded or run.
    pub fn transcribe<S: AsRef<str>>(
        &self,
        samples: &[i16],
        language: SpeechLanguage,
        vocabulary: &[S],
    ) -> Result<String, SpeechError> {
        self.uses.fetch_add(1, Ordering::AcqRel);
        // Silent takes skip the model: Whisper would only hallucinate "you" there.
        if is_silent(samples) {
            return Ok(String::new());
        }
        let audio: Vec<f32> = samples
            .iter()
            .map(|sample| f32::from(*sample) / 32768.0)
            .collect();
        let prompt = initial_prompt(vocabulary);

        let mut inner = self.lock();
        let recent = inner.recent_language;
        let state = self.loaded_state(&mut inner)?;
        let (code, remember) = match language.whisper_code() {
            Some(code) => (code, false),
            None => detect_language(state, &audio, recent)?,
        };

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
        params.set_initial_prompt(&prompt);
        // Suppress the English-biased “thank you” / silence hallucinations on short clips.
        params.set_suppress_blank(true);
        params.set_suppress_nst(true);

        state.full(params, &audio).map_err(transcribe_error)?;
        let segments = state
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
            .collect::<Result<Vec<_>, SpeechError>>()?;
        if remember {
            inner.recent_language = Some(code);
        }
        Ok(speech_text(&segments, &prompt))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic while holding the lock leaves at worst an unloaded model.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn loaded_state<'a>(&self, inner: &'a mut Inner) -> Result<&'a mut WhisperState, SpeechError> {
        if let Some(state) = inner.state.take() {
            return Ok(inner.state.insert(state));
        }
        WHISPER_LOGS.call_once(|| {
            // Keep whisper.cpp from flooding stderr in the GUI process.
            whisper_rs::install_logging_hooks();
        });
        let path = self
            .model_path
            .to_str()
            .ok_or_else(|| SpeechError::Transcribe("model path is not valid UTF-8".into()))?;
        let context = WhisperContext::new_with_params(path, WhisperContextParameters::default())
            .map_err(transcribe_error)?;
        let state = context.create_state().map_err(transcribe_error)?;
        Ok(inner.state.insert(state))
    }
}

/// Detects the spoken language and settles close calls with the `recent`
/// language or the system language. Returns the code and whether the
/// detection was clear enough to remember.
fn detect_language(
    state: &mut WhisperState,
    audio: &[f32],
    recent: Option<&'static str>,
) -> Result<(&'static str, bool), SpeechError> {
    let threads = usize::try_from(num_threads()).unwrap_or(4);
    state.pcm_to_mel(audio, threads).map_err(transcribe_error)?;
    let (id, probabilities) = state.lang_detect(0, threads).map_err(transcribe_error)?;
    let probability = |id: i32| {
        usize::try_from(id)
            .ok()
            .and_then(|index| probabilities.get(index).copied())
    };
    let code = whisper_rs::get_lang_str(id)
        .ok_or_else(|| SpeechError::Transcribe(format!("unknown language id {id}")))?;
    let detected = (code, probability(id).unwrap_or(0.0));
    let preferred = recent.or_else(system_language).and_then(|preferred| {
        let id = whisper_rs::get_lang_id(preferred)?;
        Some((whisper_rs::get_lang_str(id)?, probability(id)?))
    });
    let choice = language::choose(detected, preferred);
    Ok((choice.code, choice.confident))
}

/// The system's language as a Whisper code, read once.
fn system_language() -> Option<&'static str> {
    static SYSTEM: OnceLock<Option<String>> = OnceLock::new();
    SYSTEM
        .get_or_init(|| sys_locale::get_locale().and_then(|locale| primary_subtag(&locale)))
        .as_deref()
}

fn transcribe_error(err: impl std::fmt::Display) -> SpeechError {
    SpeechError::Transcribe(err.to_string())
}

fn num_threads() -> i32 {
    std::thread::available_parallelism()
        .map_or(4, |n| i32::try_from(n.get().clamp(2, 8)).unwrap_or(4))
}

#[cfg(test)]
mod tests;
