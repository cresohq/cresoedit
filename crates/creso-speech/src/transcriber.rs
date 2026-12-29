//! Offline Whisper transcription of 16 kHz mono PCM.
//!
//! A [`Transcriber`] loads its model on first use and keeps it between takes,
//! so only the first dictation pays for loading it. The host unloads it again
//! after a quiet spell with [`Transcriber::unload_if_unused_since`].

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use tracing::warn;

use crate::SpeechError;
use crate::engine::Engine;
use crate::gpu::{self, GpuWhisper};
use crate::language::{self, primary_subtag};
use crate::prompt::initial_prompt;
use crate::segments::{Segment, speech_text};
use crate::silence::is_silent;

/// How long a graphics card that failed is left alone. It may only have been short of memory.
const CARD_FAILED_FOR: Duration = Duration::from_mins(10);
/// How long a computer without a graphics card is not asked for one again.
const NO_CARD_FOR: Duration = Duration::from_hours(24);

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
    /// Force the language with this Whisper code, such as `fr`.
    Code(&'static str),
}

impl SpeechLanguage {
    const fn whisper_code(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::German => Some("de"),
            Self::English => Some("en"),
            Self::Code(code) => Some(code),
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
    /// The loaded model.
    engine: Option<Engine>,
    /// Until when the model is loaded without looking for a graphics card.
    no_card_until: Option<Instant>,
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
        self.lock().engine.is_some()
    }

    /// Loads the model now, so the next [`Self::transcribe`] starts at once.
    ///
    /// # Errors
    /// Returns [`SpeechError::Transcribe`] when the model cannot be loaded.
    pub fn preload(&self) -> Result<(), SpeechError> {
        self.uses.fetch_add(1, Ordering::AcqRel);
        let mut inner = self.lock();
        self.loaded_engine(&mut inner).map(|_| ())
    }

    /// Frees the model unless it was used after [`Self::uses`] returned
    /// `uses`. Returns whether it was unloaded.
    pub fn unload_if_unused_since(&self, uses: u64) -> bool {
        let mut inner = self.lock();
        if self.uses() != uses || inner.engine.is_none() {
            return false;
        }
        inner.engine = None;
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
        let prompt = initial_prompt(vocabulary);

        let mut inner = self.lock();
        let recent = inner.recent_language;
        let take = Take {
            samples,
            language,
            recent,
            prompt: &prompt,
        };
        let engine = self.loaded_engine(&mut inner)?;
        let (segments, spoken) = match take.write_down(engine) {
            Err(err) if engine.is_on_graphics_card() => {
                warn!(%err, "Whisper goes on without the graphics card");
                inner.engine = None;
                inner.no_card_until = Some(Instant::now() + CARD_FAILED_FOR);
                take.write_down(self.loaded_engine(&mut inner)?)?
            }
            written => written?,
        };
        if spoken.is_some() {
            inner.recent_language = spoken;
        }
        Ok(speech_text(&segments, &prompt))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic while holding the lock leaves at worst an unloaded model.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Loads the model on a graphics card when there is one, else into this process.
    fn loaded_engine<'a>(&self, inner: &'a mut Inner) -> Result<&'a mut Engine, SpeechError> {
        if let Some(engine) = inner.engine.take() {
            return Ok(inner.engine.insert(engine));
        }
        let engine = match self.graphics_card(inner) {
            Some(engine) => engine,
            None => Engine::load(&self.model_path)?,
        };
        Ok(inner.engine.insert(engine))
    }

    fn graphics_card(&self, inner: &mut Inner) -> Option<Engine> {
        if inner
            .no_card_until
            .is_some_and(|until| Instant::now() < until)
            || !self.model_path.is_file()
        {
            return None;
        }
        let missing_for = match GpuWhisper::start(&gpu::program()?, &self.model_path) {
            Ok(Some(whisper)) => return Some(Engine::GraphicsCard(whisper)),
            Ok(None) => NO_CARD_FOR,
            Err(err) => {
                warn!(%err, "Whisper does not run on the graphics card");
                CARD_FAILED_FOR
            }
        };
        inner.no_card_until = Some(Instant::now() + missing_for);
        None
    }
}

/// One dictation or sentence.
struct Take<'a> {
    samples: &'a [i16],
    language: SpeechLanguage,
    recent: Option<&'static str>,
    prompt: &'a str,
}

impl Take<'_> {
    /// The segments, and the language if it was detected clearly.
    fn write_down(
        &self,
        engine: &mut Engine,
    ) -> Result<(Vec<Segment>, Option<&'static str>), SpeechError> {
        let (code, remember) = match self.language.whisper_code() {
            Some(code) => (code, false),
            None => detect_language(engine, self.samples, self.recent)?,
        };
        let segments = engine.write_down(self.samples, code, self.prompt)?;
        Ok((segments, remember.then_some(code)))
    }
}

/// Detects the spoken language and settles close calls with the `recent`
/// language or the system language. Returns the code and whether the
/// detection was clear enough to remember.
fn detect_language(
    engine: &mut Engine,
    samples: &[i16],
    recent: Option<&'static str>,
) -> Result<(&'static str, bool), SpeechError> {
    let preferred = recent
        .or_else(system_language)
        .and_then(|code| whisper_rs::get_lang_str(whisper_rs::get_lang_id(code)?));
    let (detected, probability) = engine.detect(samples, preferred)?;
    let choice = language::choose(detected, preferred.zip(probability));
    Ok((choice.code, choice.confident))
}

/// The system's language as a Whisper code, read once.
fn system_language() -> Option<&'static str> {
    static SYSTEM: OnceLock<Option<String>> = OnceLock::new();
    SYSTEM
        .get_or_init(|| sys_locale::get_locale().and_then(|locale| primary_subtag(&locale)))
        .as_deref()
}

#[cfg(test)]
mod tests;
