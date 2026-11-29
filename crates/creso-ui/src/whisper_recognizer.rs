//! Local Whisper [`SpeechRecognizer`] that buffers audio and transcribes on stop.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use creso_speech::{SpeechLanguage, transcribe_i16};
use gpui_kit::App;
use gpui_kit::component::speech::{
    AudioFormat, RecognitionSession, SpeechError, SpeechRecognizer, SpeechSink,
};

/// Buffers microphone PCM and runs Whisper after the user stops dictation.
#[derive(Debug, Clone)]
pub(crate) struct WhisperRecognizer {
    model_path: PathBuf,
    language: SpeechLanguage,
}

impl WhisperRecognizer {
    pub(crate) const fn new(model_path: PathBuf, language: SpeechLanguage) -> Self {
        Self {
            model_path,
            language,
        }
    }
}

impl SpeechRecognizer for WhisperRecognizer {
    fn audio_format(&self) -> AudioFormat {
        AudioFormat::default()
    }

    fn is_available(&self, _: &App) -> bool {
        self.model_path.is_file()
    }

    fn start(
        &self,
        sink: SpeechSink,
        cx: &mut App,
    ) -> Result<Box<dyn RecognitionSession>, SpeechError> {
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
