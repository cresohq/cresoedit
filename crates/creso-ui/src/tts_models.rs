//! Install state for local Piper TTS voices (Settings → Speech).

use std::collections::BTreeMap;

use creso_speech::{
    TTS_MODELS, TtsModelSpec, download_tts_model, remove_tts_model, tts_model_installed,
};
use gpui_kit::{App, BorrowAppContext, Global};
use tracing::warn;

use crate::speech_models::SpeechModelState;

/// Global map of Piper TTS voice install states.
pub(crate) struct TtsModels(BTreeMap<&'static str, SpeechModelState>);

impl Global for TtsModels {}

impl TtsModels {
    pub(crate) fn init(cx: &mut App) {
        let mut map = BTreeMap::new();
        for spec in TTS_MODELS {
            let state = if tts_model_installed(spec.id) {
                SpeechModelState::Installed
            } else {
                SpeechModelState::Available
            };
            map.insert(spec.id, state);
        }
        cx.set_global(Self(map));
    }

    pub(crate) fn status(&self, id: &str) -> &SpeechModelState {
        self.0.get(id).unwrap_or(&SpeechModelState::Available)
    }

    pub(crate) fn install(spec: &'static TtsModelSpec, cx: &mut App) {
        if !cx.global::<Self>().status(spec.id).can_install() {
            return;
        }
        Self::set_status(spec.id, SpeechModelState::Installing, cx);
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move { download_tts_model(spec) })
                .await;
            cx.update(|cx| {
                let state = match result {
                    Ok(_) => SpeechModelState::Installed,
                    Err(err) => {
                        warn!(model = spec.id, ?err, "TTS voice download failed");
                        SpeechModelState::Failed(err.to_string())
                    }
                };
                Self::set_status(spec.id, state, cx);
            });
        })
        .detach();
    }

    pub(crate) fn remove(spec: &'static TtsModelSpec, cx: &mut App) {
        if !matches!(
            cx.global::<Self>().status(spec.id),
            SpeechModelState::Installed | SpeechModelState::Failed(_)
        ) {
            return;
        }
        Self::set_status(spec.id, SpeechModelState::Removing, cx);
        let id = spec.id;
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move { remove_tts_model(id) })
                .await;
            cx.update(|cx| {
                let state = match result {
                    Ok(()) => SpeechModelState::Available,
                    Err(err) => SpeechModelState::Failed(err.to_string()),
                };
                Self::set_status(id, state, cx);
            });
        })
        .detach();
    }

    fn set_status(id: &'static str, state: SpeechModelState, cx: &mut App) {
        cx.update_global::<Self, _>(|models, _| {
            models.0.insert(id, state);
        });
    }
}
