//! Local Whisper [`SpeechRecognizer`] that buffers audio and transcribes on stop.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use creso_speech::{SpeechLanguage, transcribe_i16};
use gpui_kit::App;
use gpui_kit::component::speech::{
    AudioFormat, RecognitionSession, SpeechError, SpeechRecognizer, SpeechSink,
};

/// How long a model-file check stays valid. The composer asks on every render frame.
const AVAILABILITY_TTL: Duration = Duration::from_secs(2);

/// Buffers microphone PCM and runs Whisper after the user stops dictation.
#[derive(Debug, Clone)]
pub(crate) struct WhisperRecognizer {
    model_path: PathBuf,
    language: SpeechLanguage,
    /// Last model-file check, so rendering does not `stat` the model every frame.
    availability: Cell<Option<(Instant, bool)>>,
}

impl WhisperRecognizer {
    pub(crate) const fn new(model_path: PathBuf, language: SpeechLanguage) -> Self {
        Self {
            model_path,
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
        let available = self.model_path.is_file();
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
        if !self.model_path.is_file() {
            return Err(SpeechError::Unsupported);
        }
        sink.ready(cx);
        Ok(Box::new(WhisperSession {
            model_path: self.model_path.clone(),
            language: self.language,
            sink,
            samples: Rc::new(RefCell::new(Vec::new())),
            finishing: false,
        }))
    }
}

struct WhisperSession {
    model_path: PathBuf,
    language: SpeechLanguage,
    sink: SpeechSink,
    samples: Rc<RefCell<Vec<i16>>>,
    finishing: bool,
}

impl RecognitionSession for WhisperSession {
    fn push_audio(&mut self, samples: &[i16], _: &mut App) {
        if self.finishing {
            return;
        }
        self.samples.borrow_mut().extend_from_slice(samples);
    }

    fn finish(&mut self, cx: &mut App) {
        if self.finishing {
            return;
        }
        self.finishing = true;

        let samples = std::mem::take(&mut *self.samples.borrow_mut());
        let model_path = self.model_path.clone();
        let language = self.language;
        let sink = self.sink.clone();

        // Whisper can take well beyond the default 3s stop timeout on longer takes.
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move { transcribe_i16(&model_path, &samples, language) })
                .await;
            cx.update(|cx| match result {
                Ok(text) => {
                    if !text.is_empty() {
                        sink.phrase(text, cx);
                    }
                    sink.finish(cx);
                }
                Err(err) => {
                    sink.error(SpeechError::recognizer(err), cx);
                }
            });
        })
        .detach();
    }
}

/// Stop-timeout while Whisper runs on the background executor.
pub(crate) const WHISPER_STOP_TIMEOUT: Duration = Duration::from_secs(120);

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
