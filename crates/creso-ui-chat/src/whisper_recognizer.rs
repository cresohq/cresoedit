//! Local Whisper [`SpeechRecognizer`] that buffers audio and transcribes on stop.
//!
//! The model loads in the background as soon as recording starts, so it is
//! usually ready when the user stops, and stays loaded between takes until
//! `MODEL_IDLE_UNLOAD` passes without dictation.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use creso_kit::component::speech::{
    AudioFormat, RecognitionSession, SpeechError, SpeechRecognizer, SpeechSink,
};
use creso_kit::{App, Global};
use creso_speech::{SpeechLanguage, Transcriber};
use tracing::warn;

/// How long a model-file check stays valid. The composer asks on every render frame.
const AVAILABILITY_TTL: Duration = Duration::from_secs(2);

/// How long the model stays in memory after the last dictation.
const MODEL_IDLE_UNLOAD: Duration = Duration::from_mins(5);

/// The loaded Whisper model and the dictation vocabulary, shared by every
/// recognizer so that changing the language or the vocabulary keeps the model.
#[derive(Default)]
pub struct WhisperDictation {
    transcriber: Option<Arc<Transcriber>>,
    vocabulary: Arc<[String]>,
}

impl std::fmt::Debug for WhisperDictation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WhisperDictation").finish_non_exhaustive()
    }
}

impl Global for WhisperDictation {}

impl WhisperDictation {
    /// Uses `vocabulary` for the next transcription. Leaves the global alone
    /// when nothing changed.
    pub fn set_vocabulary(vocabulary: &[String], cx: &mut App) {
        if cx
            .try_global::<Self>()
            .is_some_and(|dictation| *dictation.vocabulary == *vocabulary)
        {
            return;
        }
        cx.default_global::<Self>().vocabulary = vocabulary.into();
    }

    pub(crate) fn vocabulary(cx: &App) -> Arc<[String]> {
        cx.try_global::<Self>()
            .map_or_else(Arc::default, |dictation| dictation.vocabulary.clone())
    }

    /// The transcriber for `model_path`, reusing the loaded one when the path
    /// is the same. Another path frees the old model once it is not in use.
    pub fn transcriber(model_path: PathBuf, cx: &mut App) -> Arc<Transcriber> {
        let current = cx
            .try_global::<Self>()
            .and_then(|dictation| dictation.transcriber.clone());
        if let Some(transcriber) = current
            .as_ref()
            .filter(|transcriber| transcriber.model_path() == model_path)
        {
            return transcriber.clone();
        }
        if let Some(old) = current {
            // Pending idle timers still hold it; free its memory now.
            cx.background_executor()
                .spawn(async move { old.unload_if_unused_since(old.uses()) })
                .detach();
        }
        let transcriber = Arc::new(Transcriber::new(model_path));
        cx.default_global::<Self>().transcriber = Some(transcriber.clone());
        transcriber
    }
}

/// Buffers microphone PCM and runs Whisper after the user stops dictation.
#[derive(Debug, Clone)]
pub(crate) struct WhisperRecognizer {
    transcriber: Arc<Transcriber>,
    language: SpeechLanguage,
    /// Last model-file check, so rendering does not `stat` the model every frame.
    availability: Cell<Option<(Instant, bool)>>,
}

impl WhisperRecognizer {
    pub(crate) fn new(model_path: PathBuf, language: SpeechLanguage, cx: &mut App) -> Self {
        Self {
            transcriber: WhisperDictation::transcriber(model_path, cx),
            language,
            availability: Cell::new(None),
        }
    }
}

/// Returns the cached availability while it is younger than [`AVAILABILITY_TTL`].
fn fresh_availability(cached: Option<(Instant, bool)>, now: Instant) -> Option<bool> {
    let (checked_at, available) = cached?;
    (now.saturating_duration_since(checked_at) < AVAILABILITY_TTL).then_some(available)
}

/// Frees the model when nobody used it for [`MODEL_IDLE_UNLOAD`] after the
/// use that left the count at `uses`, waiting longer while `recording` is set
/// (a take longer than the idle time still needs the model when it stops).
pub(crate) fn unload_when_idle(
    transcriber: Arc<Transcriber>,
    uses: u64,
    recording: Option<Arc<AtomicBool>>,
    cx: &App,
) {
    let executor = cx.background_executor().clone();
    cx.background_executor()
        .spawn(async move {
            executor.timer(MODEL_IDLE_UNLOAD).await;
            while recording
                .as_ref()
                .is_some_and(|recording| recording.load(Ordering::Acquire))
            {
                executor.timer(MODEL_IDLE_UNLOAD).await;
            }
            transcriber.unload_if_unused_since(uses);
        })
        .detach();
}

impl SpeechRecognizer for WhisperRecognizer {
    fn audio_format(&self) -> AudioFormat {
        AudioFormat::default()
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "legacy UI-thread I/O: at most one stat per AVAILABILITY_TTL"
    )]
    fn is_available(&self, _: &App) -> bool {
        let now = Instant::now();
        if let Some(available) = fresh_availability(self.availability.get(), now) {
            return available;
        }
        let available = self.transcriber.model_path().is_file();
        self.availability.set(Some((now, available)));
        available
    }

    fn start(
        &self,
        sink: SpeechSink,
        cx: &mut App,
    ) -> Result<Box<dyn RecognitionSession>, SpeechError> {
        #[expect(
            clippy::disallowed_methods,
            reason = "legacy UI-thread I/O: one stat when dictation starts"
        )]
        if !self.transcriber.model_path().is_file() {
            return Err(SpeechError::Unsupported);
        }
        // Load the model while the user speaks, so stopping only waits for Whisper.
        let recording = Arc::new(AtomicBool::new(true));
        let transcriber = self.transcriber.clone();
        let preload = cx.background_executor().spawn(async move {
            if let Err(error) = transcriber.preload() {
                warn!(%error, "Could not preload the Whisper model");
            }
            let uses = transcriber.uses();
            (transcriber, uses)
        });
        let still_recording = recording.clone();
        cx.spawn(async move |cx| {
            let (transcriber, uses) = preload.await;
            cx.update(|cx| unload_when_idle(transcriber, uses, Some(still_recording), cx));
        })
        .detach();
        // `ready` waits for the first audio: the microphone takes a moment to
        // open, and the button shows the take as recording only once it hears.
        Ok(Box::new(WhisperSession {
            transcriber: self.transcriber.clone(),
            language: self.language,
            sink,
            samples: Rc::new(RefCell::new(Vec::new())),
            recording,
            hearing: false,
            finishing: false,
        }))
    }
}

struct WhisperSession {
    transcriber: Arc<Transcriber>,
    language: SpeechLanguage,
    sink: SpeechSink,
    samples: Rc<RefCell<Vec<i16>>>,
    /// Set until the take is finished or dropped; keeps the model loaded.
    recording: Arc<AtomicBool>,
    /// The microphone delivered audio and the sink was told it is ready.
    hearing: bool,
    finishing: bool,
}

impl RecognitionSession for WhisperSession {
    fn push_audio(&mut self, samples: &[i16], cx: &mut App) {
        if self.finishing {
            return;
        }
        if !self.hearing && !samples.is_empty() {
            self.hearing = true;
            self.sink.ready(cx);
        }
        self.samples.borrow_mut().extend_from_slice(samples);
    }

    fn finish(&mut self, cx: &mut App) {
        if self.finishing {
            return;
        }
        self.finishing = true;
        self.recording.store(false, Ordering::Release);

        let samples = std::mem::take(&mut *self.samples.borrow_mut());
        let transcriber = self.transcriber.clone();
        let language = self.language;
        let vocabulary = WhisperDictation::vocabulary(cx);
        let sink = self.sink.clone();

        // Whisper can take well beyond the default 3s stop timeout on longer takes.
        cx.spawn(async move |cx| {
            let (result, transcriber, uses) = cx
                .background_executor()
                .spawn(async move {
                    let result = transcriber.transcribe(&samples, language, &vocabulary);
                    let uses = transcriber.uses();
                    (result, transcriber, uses)
                })
                .await;
            cx.update(|cx| {
                unload_when_idle(transcriber, uses, None, cx);
                match result {
                    Ok(text) => {
                        if !text.is_empty() {
                            sink.phrase(text, cx);
                        }
                        sink.finish(cx);
                    }
                    Err(err) => {
                        sink.error(SpeechError::recognizer(err), cx);
                    }
                }
            });
        })
        .detach();
    }
}

impl Drop for WhisperSession {
    fn drop(&mut self) {
        // A cancelled take: the idle timer may free the model again.
        self.recording.store(false, Ordering::Release);
    }
}

/// Stop-timeout while Whisper runs on the background executor. Long takes with
/// a large model on a slow CPU take minutes; the timeout only guards a hang.
pub(crate) const WHISPER_STOP_TIMEOUT: Duration = Duration::from_mins(10);

/// How long the microphone keeps recording after the user stops, so the last
/// word is not cut off while it fades out.
pub(crate) const WHISPER_STOP_TAIL: Duration = Duration::from_millis(300);

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{AVAILABILITY_TTL, fresh_availability};

    #[test]
    fn availability_is_cached_only_within_the_ttl() {
        let now = Instant::now();
        assert_eq!(fresh_availability(None, now), None);
        assert_eq!(fresh_availability(Some((now, true)), now), Some(true));
        let later = now + AVAILABILITY_TTL;
        assert_eq!(fresh_availability(Some((now, false)), later), None);
        let soon = now + Duration::from_millis(10);
        assert_eq!(fresh_availability(Some((now, false)), soon), Some(false));
    }
}
