//! Live calls of the phone app: starts them with a chat of this computer.
//!
//! Unused means free: nothing exists here until a phone opens the first call.

use creso_kit::App;
use creso_live::{CallSetup, SpeechModel, refuse};
use creso_remote::{LiveCaller, LiveProblem, RemoteBridge};

use crate::app_state;
use creso_ui_chat::live_voice::calls;
use creso_ui_chat::speech_models::{DictationModel, SpeechModels};
use creso_ui_chat::whisper_recognizer::WhisperDictation;

/// Starts or resumes the call a phone asks for.
pub(crate) fn open(caller: LiveCaller, bridge: RemoteBridge, cx: &mut App) {
    let calls = calls(cx);
    let Some(caller) = calls.resume(caller) else {
        return;
    };
    let phone = caller.outgoing.clone();
    if calls.is_busy() {
        return refuse(
            &phone,
            LiveProblem::Busy,
            tr!("remote.live_call.another_device_is_in_a_call"),
        );
    }
    let probed = SpeechModels::ensure_probed(cx);
    cx.spawn(async move |cx| {
        probed.await;
        let speech_model = cx.update(speech_model);
        cx.background_executor()
            .spawn(async move {
                let Some(voice_program) = creso_live::voice_program() else {
                    let message = tr!("remote.live_call.this_version_has_no_voice_for");
                    return refuse(&phone, LiveProblem::NoVoice, message);
                };
                let Some(voice_files) = creso_speech::installed_voice_model() else {
                    let message = tr!("remote.live_call.download_the_voice_in_settings");
                    return refuse(&phone, LiveProblem::NoVoiceModel, message);
                };
                calls.start(
                    caller,
                    CallSetup {
                        bridge,
                        voice_program,
                        voice_files,
                        speech_model,
                    },
                );
            })
            .await;
    })
    .detach();
}

/// The Whisper model dictation uses, with the vocabulary of the settings. Without one, the phone
/// recognizes speech alone.
fn speech_model(cx: &mut App) -> Option<SpeechModel> {
    let config = app_state::config(cx);
    let vocabulary = config.speech_vocabulary.as_slice().into();
    let model = cx
        .global::<SpeechModels>()
        .dictation_model(&config.speech_model);
    let DictationModel::Ready(id) = model else {
        return None;
    };
    Some(SpeechModel {
        transcriber: WhisperDictation::transcriber(
            creso_speech::model_path(creso_speech::model_spec(id)?),
            cx,
        ),
        vocabulary,
    })
}
