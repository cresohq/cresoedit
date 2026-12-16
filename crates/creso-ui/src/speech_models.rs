//! Install state for local Whisper models (Settings → Speech).

use std::collections::BTreeMap;

use creso_speech::{SPEECH_MODELS, SpeechModelSpec, download_model, model_installed, remove_model};
use gpui_kit::{App, BorrowAppContext, Global};
use tracing::warn;

/// Download / install lifecycle for one catalog model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SpeechModelState {
    /// Not on disk yet.
    Available,
    /// Download in flight.
    Installing,
    /// Present and checksum-verified at last check.
    Installed,
    /// Removal in flight.
    Removing,
    /// Last operation failed.
    Failed(String),
    /// Removal failed. Retry must not start a download.
    RemovalFailed(String),
}

impl SpeechModelState {
    pub(crate) const fn can_install(&self) -> bool {
        matches!(self, Self::Available | Self::Failed(_))
    }
}

#[test]
fn failed_removal_cannot_start_download() {
    assert!(!SpeechModelState::RemovalFailed(String::new()).can_install());
    assert!(SpeechModelState::Failed(String::new()).can_install());
}

/// Global map of Whisper model install states.
pub(crate) struct SpeechModels(BTreeMap<&'static str, SpeechModelState>);

impl Global for SpeechModels {}

impl SpeechModels {
    pub(crate) fn init(cx: &mut App) {
        cx.background_executor()
            .spawn(async {
                if let Err(error) = creso_speech::remove_legacy_voices() {
                    warn!(%error, "Could not remove retired voices");
                }
            })
            .detach();
        let mut map = BTreeMap::new();
        for spec in SPEECH_MODELS {
            let state = if model_installed(spec.id) {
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

    pub(crate) fn install(spec: &'static SpeechModelSpec, cx: &mut App) {
        if !cx.global::<Self>().status(spec.id).can_install() {
            return;
        }
        Self::set_status(spec.id, SpeechModelState::Installing, cx);
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move { download_model(spec) })
                .await;
            cx.update(|cx| {
                let state = match result {
                    Ok(_) => SpeechModelState::Installed,
                    Err(err) => {
                        warn!(model = spec.id, ?err, "Whisper model download failed");
                        SpeechModelState::Failed(err.to_string())
                    }
                };
                Self::set_status(spec.id, state, cx);
            });
        })
        .detach();
    }

    pub(crate) fn remove(spec: &'static SpeechModelSpec, cx: &mut App) {
        if !matches!(
            cx.global::<Self>().status(spec.id),
            SpeechModelState::Installed | SpeechModelState::RemovalFailed(_)
        ) {
            return;
        }
        Self::set_status(spec.id, SpeechModelState::Removing, cx);
        let id = spec.id;
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move { remove_model(id) })
                .await;
            cx.update(|cx| {
                let state = match result {
                    Ok(()) => SpeechModelState::Available,
                    Err(err) => SpeechModelState::RemovalFailed(err.to_string()),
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
