//! Install state for local Whisper models (Settings → Speech).
//!
//! Startup does not look at the disk: the inventory is probed once, on the
//! background executor, the first time something needs it
//! ([`SpeechModels::ensure_probed`]).

use std::collections::BTreeMap;

use creso_speech::{SPEECH_MODELS, SpeechModelSpec, download_model, model_installed, remove_model};
use futures_util::FutureExt as _;
use futures_util::future::Shared;
use gpui_kit::{App, BorrowAppContext, Global, Task};
use tracing::warn;

/// Download / install lifecycle for one catalog model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SpeechModelState {
    /// The disk has not been checked yet.
    Checking,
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

    pub(crate) const fn is_checking(&self) -> bool {
        matches!(self, Self::Checking)
    }
}

/// What a click on the microphone can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DictationModel {
    /// This installed model transcribes.
    Ready(&'static str),
    /// The disk has not been checked yet.
    Checking,
    /// Nothing is installed yet, but a download is running.
    Downloading,
    /// Nothing is installed.
    Missing,
}

/// The disk check, shared by everyone who waits for it.
type Probe = Shared<Task<()>>;

/// Global map of Whisper model install states.
#[derive(Default)]
pub(crate) struct SpeechModels {
    /// States set by the probe or by install/remove. A missing id is unknown.
    states: BTreeMap<&'static str, SpeechModelState>,
    /// Whether the probe results are in `states`.
    probed: bool,
    /// Started by the first [`Self::ensure_probed`].
    probe: Option<Probe>,
}

impl Global for SpeechModels {}

impl SpeechModels {
    /// Installs the global without touching the disk.
    pub(crate) fn init(cx: &mut App) {
        cx.set_global(Self::default());
    }

    /// Deletes the voices of the retired read-aloud engine on the background executor.
    pub(crate) fn remove_retired_voices(cx: &App) {
        cx.background_executor()
            .spawn(async {
                if let Err(error) = creso_speech::remove_legacy_voices() {
                    warn!(%error, "Could not remove retired voices");
                }
            })
            .detach();
    }

    pub(crate) fn status(&self, id: &str) -> &SpeechModelState {
        match self.states.get(id) {
            Some(state) => state,
            None if self.probed => &SpeechModelState::Available,
            None => &SpeechModelState::Checking,
        }
    }

    /// The model to dictate with: `preferred` when it is installed, otherwise the most accurate
    /// installed one, so a downloaded model works without being selected first.
    pub(crate) fn dictation_model(&self, preferred: &str) -> DictationModel {
        let installed =
            |spec: &&SpeechModelSpec| matches!(self.status(spec.id), SpeechModelState::Installed);
        if let Some(spec) = SPEECH_MODELS
            .iter()
            .filter(installed)
            .find(|spec| spec.id == preferred)
        {
            return DictationModel::Ready(spec.id);
        }
        if self.status(preferred).is_checking() {
            return DictationModel::Checking;
        }
        if let Some(spec) = SPEECH_MODELS.iter().rfind(installed) {
            return DictationModel::Ready(spec.id);
        }
        if SPEECH_MODELS
            .iter()
            .any(|spec| matches!(self.status(spec.id), SpeechModelState::Installing))
        {
            DictationModel::Downloading
        } else {
            DictationModel::Missing
        }
    }

    /// Whether downloading a model should also select it: the selected one cannot be used.
    pub(crate) fn download_selects(&self, selected: &str) -> bool {
        matches!(
            self.status(selected),
            SpeechModelState::Available
                | SpeechModelState::Failed(_)
                | SpeechModelState::RemovalFailed(_)
        )
    }

    /// Whether the disk probe has started (used by tests and callers that
    /// must not trigger it).
    #[cfg(test)]
    pub(crate) const fn probe_started(&self) -> bool {
        self.probe.is_some()
    }

    /// Starts the inventory probe on first use and returns a future that
    /// resolves once its results are in the global.
    pub(crate) fn ensure_probed(cx: &mut App) -> Probe {
        if let Some(probe) = &cx.global::<Self>().probe {
            return probe.clone();
        }
        let probe = cx
            .spawn(async move |cx| {
                let found = cx
                    .background_executor()
                    .spawn(async { probe_disk(model_installed) })
                    .await;
                cx.update_global::<Self, _>(|models, _| models.apply_probe(found));
            })
            .shared();
        cx.global_mut::<Self>().probe = Some(probe.clone());
        probe
    }

    /// Records probe results. States set by an install or removal that
    /// happened meanwhile are newer and stay.
    fn apply_probe(&mut self, found: Vec<(&'static str, SpeechModelState)>) {
        for (id, state) in found {
            self.states.entry(id).or_insert(state);
        }
        self.probed = true;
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
            models.states.insert(id, state);
        });
    }
}

/// Install state of every catalog model, from `installed` (a disk check).
fn probe_disk(installed: impl Fn(&str) -> bool) -> Vec<(&'static str, SpeechModelState)> {
    SPEECH_MODELS
        .iter()
        .map(|spec| {
            let state = if installed(spec.id) {
                SpeechModelState::Installed
            } else {
                SpeechModelState::Available
            };
            (spec.id, state)
        })
        .collect()
}

#[cfg(test)]
mod tests;
