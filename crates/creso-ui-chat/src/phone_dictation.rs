//! Dictation of the phone app: writes down what the phone recorded. It shares the loaded Whisper
//! model with the microphone in the chats and with Live calls.

use std::sync::Arc;

use creso_core::AppConfig;
use creso_kit::App;
use creso_remote::{Dictation, DictationError, DictationReply};
use creso_speech::{SpeechLanguage, Transcriber};
use tracing::warn;

use crate::speech_models::{DictationModel, SpeechModels};
use crate::whisper_recognizer::{WhisperDictation, unload_when_idle};

/// The model and the language the user chose for dictation.
#[derive(Debug, Clone)]
pub struct DictationChoice {
    model: String,
    language: SpeechLanguage,
}

impl DictationChoice {
    pub fn of(config: &AppConfig) -> Self {
        Self {
            model: config.speech_model.clone(),
            language: SpeechLanguage::from_locale(config.speech_locale.as_deref()),
        }
    }
}

/// Does what the phone asks for.
pub fn answer(what: Dictation, reply: DictationReply, choice: DictationChoice, cx: &mut App) {
    let DictationChoice { model, language } = choice;
    let probed = SpeechModels::ensure_probed(cx);
    cx.spawn(async move |cx| {
        probed.await;
        let (transcriber, vocabulary) =
            match cx.update(|cx| (transcriber(&model, cx), WhisperDictation::vocabulary(cx))) {
                (Ok(transcriber), vocabulary) => (transcriber, vocabulary),
                (Err(missing), _) => return reply.respond(Err(missing)),
            };
        let work = transcriber.clone();
        cx.background_executor()
            .spawn(async move {
                match what {
                    Dictation::Prepare => {
                        // The user speaks already; the model may take its time.
                        reply.respond(Ok(String::new()));
                        if let Err(error) = work.preload() {
                            warn!(%error, "Could not preload the Whisper model");
                        }
                    }
                    Dictation::WriteDown(sound) => {
                        let written = work.transcribe(&samples(&sound.0), language, &vocabulary);
                        reply.respond(written.map_err(|error| {
                            warn!(%error, "Could not write down what a phone recorded");
                            DictationError::Failed(error.to_string())
                        }));
                    }
                }
            })
            .await;
        cx.update(|cx| {
            let uses = transcriber.uses();
            unload_when_idle(transcriber, uses, None, cx);
        });
    })
    .detach();
}

/// Whisper with the model dictation uses, or why there is none.
fn transcriber(preferred: &str, cx: &mut App) -> Result<Arc<Transcriber>, DictationError> {
    let model = cx.global::<SpeechModels>().dictation_model(preferred);
    let id = match model {
        DictationModel::Ready(id) => id,
        DictationModel::Downloading => return Err(DictationError::Downloading),
        DictationModel::Checking | DictationModel::Missing => return Err(DictationError::NoModel),
    };
    let spec = creso_speech::model_spec(id).ok_or(DictationError::NoModel)?;
    Ok(WhisperDictation::transcriber(
        creso_speech::model_path(spec),
        cx,
    ))
}

/// 16-bit little-endian sound as numbers.
fn samples(pcm: &[u8]) -> Vec<i16> {
    let (pairs, _) = pcm.as_chunks::<2>();
    pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect()
}

#[cfg(test)]
mod tests;
