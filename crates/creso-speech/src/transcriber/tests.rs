use std::path::PathBuf;

use crate::{SpeechError, model_installed, model_path, model_spec};

use super::{SpeechLanguage, Transcriber};

/// Short non-silent 16 kHz burst surrounded by silence so it passes the silence gate.
fn non_silent_tone() -> Vec<i16> {
    let mut samples = vec![0_i16; 4_000];
    samples.extend((0..8_000).map(|i| if (i / 18) % 2 == 0 { 4_000 } else { -4_000 }));
    samples.extend(std::iter::repeat_n(0_i16, 4_000));
    samples
}

fn missing_model() -> Transcriber {
    Transcriber::new(PathBuf::from("/nonexistent/cresoedit-missing-whisper.bin"))
}

#[test]
fn locale_mapping() {
    assert_eq!(
        SpeechLanguage::from_locale(Some("de-DE")),
        SpeechLanguage::German
    );
    assert_eq!(
        SpeechLanguage::from_locale(Some("en-US")),
        SpeechLanguage::English
    );
    assert_eq!(SpeechLanguage::from_locale(None), SpeechLanguage::Auto);
    assert_eq!(
        SpeechLanguage::from_locale(Some("fr-FR")),
        SpeechLanguage::Auto
    );
    assert_eq!(SpeechLanguage::German.whisper_code(), Some("de"));
    assert_eq!(SpeechLanguage::English.whisper_code(), Some("en"));
    assert_eq!(SpeechLanguage::Auto.whisper_code(), None);
}

#[test]
fn missing_model_returns_transcribe_error() {
    let transcriber = missing_model();
    let err = transcriber.transcribe::<&str>(&non_silent_tone(), SpeechLanguage::Auto, &[]);
    assert!(matches!(err, Err(SpeechError::Transcribe(_))));
    assert!(matches!(
        transcriber.preload(),
        Err(SpeechError::Transcribe(_))
    ));
    assert!(!transcriber.is_loaded());
}

#[test]
fn silent_takes_skip_the_model_but_count_as_use() -> Result<(), SpeechError> {
    let transcriber = missing_model();
    let text = transcriber.transcribe::<&str>(&vec![0; 16_000], SpeechLanguage::Auto, &[])?;
    assert_eq!(text, "");
    assert_eq!(transcriber.uses(), 1);
    Ok(())
}

#[test]
fn unloading_waits_for_a_quiet_spell() {
    let transcriber = missing_model();
    let before = transcriber.uses();
    let _ = transcriber.preload();
    // Nothing loaded: nothing to unload, whatever the count.
    assert!(!transcriber.unload_if_unused_since(transcriber.uses()));
    assert!(!transcriber.unload_if_unused_since(before));
}

#[test]
#[ignore = "needs an installed Whisper model"]
fn installed_model_stays_loaded_until_unused() -> Result<(), Box<dyn std::error::Error>> {
    let spec = ["small-q5_1", crate::DEFAULT_MODEL_ID]
        .into_iter()
        .find(|id| model_installed(id))
        .and_then(model_spec)
        .ok_or("no Whisper model installed")?;
    let transcriber = Transcriber::new(model_path(spec));
    transcriber.preload()?;
    assert!(transcriber.is_loaded());
    let uses = transcriber.uses();
    let _text = transcriber.transcribe(&non_silent_tone(), SpeechLanguage::Auto, &["Tauri"])?;
    assert!(transcriber.is_loaded());
    assert!(!transcriber.unload_if_unused_since(uses));
    assert!(transcriber.unload_if_unused_since(transcriber.uses()));
    assert!(!transcriber.is_loaded());
    Ok(())
}
