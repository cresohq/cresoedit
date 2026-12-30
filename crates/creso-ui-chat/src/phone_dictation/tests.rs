use creso_kit::TestAppContext;
use creso_remote::Pcm;
use creso_speech::SPEECH_MODELS;

use super::*;
use crate::speech_models::SpeechModelState::{self, Available, Installed, Installing};

/// What the phone hears while the first model is in `state` and no other is there.
fn ask(
    state: &SpeechModelState,
    what: Dictation,
    cx: &TestAppContext,
) -> Option<Result<String, DictationError>> {
    let (reply, heard) = DictationReply::new();
    cx.update(|cx| {
        SpeechModels::init(cx);
        for (place, spec) in SPEECH_MODELS.iter().enumerate() {
            let state = if place == 0 { state.clone() } else { Available };
            SpeechModels::pretend(spec.id, state, cx);
        }
        answer(what, reply, DictationChoice::of(&AppConfig::default()), cx);
    });
    cx.run_until_parked();
    heard.try_recv().ok()
}

#[creso_kit::test]
fn a_missing_model_is_said_at_the_start_and_at_the_end(cx: &TestAppContext) {
    let sound = || Dictation::WriteDown(Pcm(vec![0; 3200]));
    for (state, error) in [
        (Available, DictationError::NoModel),
        (Installing, DictationError::Downloading),
    ] {
        let wanted = Some(Err(error));
        assert_eq!(ask(&state, Dictation::Prepare, cx), wanted);
        assert_eq!(ask(&state, sound(), cx), wanted);
    }
    // Silence needs no model, so it is not loaded here.
    assert_eq!(ask(&Installed, sound(), cx), Some(Ok(String::new())));
}

#[test]
fn sound_is_read_as_little_endian_numbers() {
    assert_eq!(samples(&[1, 0, 0xff, 0xff, 0, 0x80, 9]), [1, -1, i16::MIN]);
}
