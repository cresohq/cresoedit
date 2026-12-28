use std::cell::Cell;

use creso_kit::TestAppContext;
use creso_speech::SPEECH_MODELS;

use super::{DictationModel, SpeechModelState, SpeechModels, probe_disk};

#[test]
fn failed_removal_cannot_start_download() {
    assert!(!SpeechModelState::RemovalFailed(String::new()).can_install());
    assert!(SpeechModelState::Failed(String::new()).can_install());
}

#[test]
fn checking_cannot_start_download() {
    assert!(!SpeechModelState::Checking.can_install());
}

fn store(states: &[(&'static str, SpeechModelState)]) -> SpeechModels {
    SpeechModels {
        states: states.iter().cloned().collect(),
        probed: true,
        probe: None,
    }
}

#[test]
fn dictation_uses_an_installed_model_even_when_another_is_selected() {
    use SpeechModelState::{Available, Failed, Installed, Installing};
    let selected = "base-q5_1";
    let pick = |models: &SpeechModels| models.dictation_model(selected);

    assert_eq!(pick(&SpeechModels::default()), DictationModel::Checking);
    assert_eq!(pick(&store(&[])), DictationModel::Missing);
    assert_eq!(
        pick(&store(&[(selected, Failed(String::new()))])),
        DictationModel::Missing
    );
    assert_eq!(
        pick(&store(&[("small-q5_1", Installing)])),
        DictationModel::Downloading
    );
    assert_eq!(
        pick(&store(&[
            ("tiny-q5_1", Installed),
            (selected, Available),
            ("small-q5_1", Installed),
        ])),
        DictationModel::Ready("small-q5_1")
    );
    assert_eq!(
        pick(&store(&[(selected, Installed), ("small-q5_1", Installed)])),
        DictationModel::Ready(selected)
    );
}

#[test]
fn a_download_is_selected_only_when_the_selected_model_is_unusable() {
    use SpeechModelState::{Failed, Installed, Installing};
    let selected = "base-q5_1";
    assert!(store(&[]).download_selects(selected));
    assert!(store(&[(selected, Failed(String::new()))]).download_selects(selected));
    assert!(!store(&[(selected, Installed)]).download_selects(selected));
    assert!(!store(&[(selected, Installing)]).download_selects(selected));
    assert!(!SpeechModels::default().download_selects(selected));
}

#[test]
fn unprobed_inventory_reports_checking() {
    let models = SpeechModels::default();
    for spec in SPEECH_MODELS {
        assert_eq!(models.status(spec.id), &SpeechModelState::Checking);
    }
}

#[test]
fn probe_checks_every_model_once() {
    let calls = Cell::new(0);
    let first = SPEECH_MODELS.first().map(|spec| spec.id);
    let found = probe_disk(|id| {
        calls.set(calls.get() + 1);
        Some(id) == first
    });
    assert_eq!(calls.get(), SPEECH_MODELS.len());
    let mut models = SpeechModels::default();
    models.apply_probe(found);
    for spec in SPEECH_MODELS {
        let expected = if Some(spec.id) == first {
            SpeechModelState::Installed
        } else {
            SpeechModelState::Available
        };
        assert_eq!(models.status(spec.id), &expected);
    }
    assert_eq!(models.status("unknown-model"), &SpeechModelState::Available);
}

#[test]
fn probe_keeps_install_and_removal_started_meanwhile() {
    let mut ids = SPEECH_MODELS.iter().map(|spec| spec.id);
    let (Some(installing), Some(removing)) = (ids.next(), ids.next()) else {
        return;
    };
    let mut models = SpeechModels::default();
    models
        .states
        .insert(installing, SpeechModelState::Installing);
    models.states.insert(removing, SpeechModelState::Removing);
    models.apply_probe(probe_disk(|id| id == removing));
    assert_eq!(models.status(installing), &SpeechModelState::Installing);
    assert_eq!(models.status(removing), &SpeechModelState::Removing);
}

#[creso_kit::test]
fn startup_does_not_probe_until_first_use(cx: &TestAppContext) {
    cx.update(SpeechModels::init);
    cx.read(|cx| assert!(!cx.global::<SpeechModels>().probe_started()));
    let first = cx.update(SpeechModels::ensure_probed);
    let second = cx.update(SpeechModels::ensure_probed);
    cx.run_until_parked();
    cx.read(|cx| {
        let models = cx.global::<SpeechModels>();
        assert!(models.probe_started());
        assert!(models.probed);
        for spec in SPEECH_MODELS {
            assert_ne!(models.status(spec.id), &SpeechModelState::Checking);
        }
    });
    assert!(first.ptr_eq(&second));
}
