//! Install state for local Whisper models and the voice of Live (Settings → Speech).
//!
//! Startup does not look at the disk: the inventory is probed once, on the
//! background executor, the first time something needs it
//! ([`SpeechModels::ensure_probed`]).

use std::collections::BTreeMap;

use creso_kit::{App, BorrowAppContext, Global, Task};
use creso_speech::{
    SPEECH_MODELS, SpeechError, SpeechModelSpec, download_model, download_voice_model,
    installed_voice_model, model_installed, remove_model, remove_voice_model,
};
use futures_util::FutureExt as _;
use futures_util::future::Shared;
use tracing::warn;

/// ID of the voice of Live in [`SpeechModels::status`].
pub const LIVE_VOICE: &str = "live-voice";

/// Download / install lifecycle for one catalog model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeechModelState {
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
    /// This installation has no program that could use it.
    Unsupported,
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
pub enum DictationModel {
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
pub struct SpeechModels {
    /// States set by the probe or by install/remove. A missing id is unknown.
    states: BTreeMap<&'static str, SpeechModelState>,
    /// Whether the probe results are in `states`.
    probed: bool,
    /// Started by the first [`Self::ensure_probed`].
    probe: Option<Probe>,
}

impl std::fmt::Debug for SpeechModels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpeechModels").finish_non_exhaustive()
    }
}

impl Global for SpeechModels {}

impl SpeechModels {
    /// Installs the global without touching the disk.
    pub fn init(cx: &mut App) {
        cx.set_global(Self::default());
    }

    /// Deletes the voices of the retired read-aloud engine on the background executor.
    pub fn remove_retired_voices(cx: &App) {
        cx.background_executor()
            .spawn(async {
                if let Err(error) = creso_speech::remove_legacy_voices() {
                    warn!(%error, "Could not remove retired voices");
                }
            })
            .detach();
    }

    pub fn status(&self, id: &str) -> &SpeechModelState {
        match self.states.get(id) {
            Some(state) => state,
            None if self.probed => &SpeechModelState::Available,
            None => &SpeechModelState::Checking,
        }
    }

    /// The model to dictate with: `preferred` when it is installed, otherwise the most accurate
    /// installed one, so a downloaded model works without being selected first.
    pub fn dictation_model(&self, preferred: &str) -> DictationModel {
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
    #[cfg(any(test, feature = "test-support"))]
    pub const fn probe_started(&self) -> bool {
        self.probe.is_some()
    }

    /// Shows `state` for `id` without a disk or network.
    #[cfg(any(test, feature = "test-support"))]
    pub fn pretend(id: &'static str, state: SpeechModelState, cx: &mut App) {
        Self::set_status(id, state, cx);
    }

    /// Starts the inventory probe on first use and returns a future that
    /// resolves once its results are in the global.
    pub fn ensure_probed(cx: &mut App) -> Probe {
        if let Some(probe) = &cx.global::<Self>().probe {
            return probe.clone();
        }
        let probe = cx
            .spawn(async move |cx| {
                let found = cx
                    .background_executor()
                    .spawn(async {
                        let mut found = probe_disk(model_installed);
                        found.push((LIVE_VOICE, probe_voice()));
                        found
                    })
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
        Self::start_install(spec.id, move || download_model(spec).map(|_| ()), cx);
    }

    pub fn install_live_voice(cx: &mut App) {
        Self::start_install(LIVE_VOICE, download_voice_model, cx);
    }

    pub fn remove(spec: &'static SpeechModelSpec, cx: &mut App) {
        Self::start_removal(spec.id, || remove_model(spec.id), cx);
    }

    pub fn remove_live_voice(cx: &mut App) {
        // A running voice still holds the files.
        crate::live_voice::free_voice(cx);
        Self::start_removal(LIVE_VOICE, remove_voice_model, cx);
    }

    fn start_install(
        id: &'static str,
        download: impl FnOnce() -> Result<(), SpeechError> + Send + 'static,
        cx: &mut App,
    ) {
        if !cx.global::<Self>().status(id).can_install() {
            return;
        }
        Self::set_status(id, SpeechModelState::Installing, cx);
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move { download() })
                .await;
            cx.update(|cx| {
                let state = match result {
                    Ok(()) => SpeechModelState::Installed,
                    Err(err) => {
                        warn!(model = id, ?err, "Speech model download failed");
                        SpeechModelState::Failed(err.to_string())
                    }
                };
                Self::set_status(id, state, cx);
            });
        })
        .detach();
    }

    fn start_removal(
        id: &'static str,
        remove: impl FnOnce() -> Result<(), SpeechError> + Send + 'static,
        cx: &mut App,
    ) {
        if !matches!(
            cx.global::<Self>().status(id),
            SpeechModelState::Installed | SpeechModelState::RemovalFailed(_)
        ) {
            return;
        }
        Self::set_status(id, SpeechModelState::Removing, cx);
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move { remove() })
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

/// Install state of the voice of Live. A disk check.
fn probe_voice() -> SpeechModelState {
    if installed_voice_model().is_some() {
        SpeechModelState::Installed
    } else if creso_live::voice_program().is_some() {
        SpeechModelState::Available
    } else {
        SpeechModelState::Unsupported
    }
}

#[cfg(test)]
mod tests;
