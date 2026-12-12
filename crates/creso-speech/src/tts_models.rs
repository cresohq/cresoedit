//! Downloadable Piper neural TTS voice catalog.

/// Language a voice speaks; decides how file names and terms are written out for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceLanguage {
    /// German (`Cargo Punkt toml`).
    German,
    /// English (`Cargo dot toml`).
    English,
}

/// Metadata for a downloadable on-device Piper voice (ONNX + JSON config).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TtsModelSpec {
    /// Stable ID used in config and on disk.
    pub id: &'static str,
    /// Short label for settings UI.
    pub label: &'static str,
    /// One-line guidance for users picking a voice.
    pub blurb: &'static str,
    /// Language the voice speaks.
    pub language: VoiceLanguage,
    /// On-disk file name for the ONNX weights.
    pub onnx_filename: &'static str,
    /// On-disk file name for the Piper JSON config.
    pub json_filename: &'static str,
    /// Hugging Face path under `rhasspy/piper-voices` for the `.onnx` file.
    pub onnx_relpath: &'static str,
    /// Exact ONNX content length in bytes.
    pub onnx_bytes: u64,
    /// Lowercase hex SHA-256 of the ONNX file.
    pub onnx_sha256: &'static str,
    /// Hugging Face path under `rhasspy/piper-voices` for the `.onnx.json` file.
    pub json_relpath: &'static str,
    /// Exact JSON content length in bytes.
    pub json_bytes: u64,
    /// Lowercase hex SHA-256 of the JSON config.
    pub json_sha256: &'static str,
}

impl TtsModelSpec {
    /// Approximate combined download size for the settings row.
    #[must_use]
    pub fn size_label(&self) -> String {
        let mb = self.onnx_bytes.saturating_add(self.json_bytes) / (1024 * 1024);
        format!("{mb} MB")
    }
}

use std::sync::OnceLock;

/// German voice, preselected when the system language is German.
pub(crate) const GERMAN_TTS_MODEL_ID: &str = "de-thorsten-medium";
/// English voice, preselected for every other system language.
pub(crate) const ENGLISH_TTS_MODEL_ID: &str = "en-lessac-medium";

/// Voices offered in Settings → Speech → Read aloud.
pub const TTS_MODELS: &[TtsModelSpec] = &[
    TtsModelSpec {
        id: "de-thorsten-medium",
        label: "German · Thorsten",
        blurb: "Natural German neural voice (Piper medium)",
        language: VoiceLanguage::German,
        onnx_filename: "de_DE-thorsten-medium.onnx",
        json_filename: "de_DE-thorsten-medium.onnx.json",
        onnx_relpath: "de/de_DE/thorsten/medium/de_DE-thorsten-medium.onnx",
        onnx_bytes: 63_221_984,
        onnx_sha256: "fd270eb3d1ebf91d763f8a0f949b1b1bebdfefaea18c3aaf8577dd34536e064f",
        json_relpath: "de/de_DE/thorsten/medium/de_DE-thorsten-medium.onnx.json",
        json_bytes: 6_455,
        json_sha256: "e5bb7410dcbbcc0be6f4544f6bc66612b315ab5cb3099ec44bb46d860bc7cca9",
    },
    TtsModelSpec {
        id: "de-kerstin-medium",
        label: "German · Kerstin",
        blurb: "Female German neural voice (Piper medium)",
        language: VoiceLanguage::German,
        onnx_filename: "de_DE-kerstin-medium.onnx",
        json_filename: "de_DE-kerstin-medium.onnx.json",
        onnx_relpath: "de/de_DE/kerstin/medium/de_DE-kerstin-medium.onnx",
        onnx_bytes: 63_221_984,
        onnx_sha256: "c56d70475fb99248a20e60dafbcd107475e60d7e01deec18ba65201d288d015d",
        json_relpath: "de/de_DE/kerstin/medium/de_DE-kerstin-medium.onnx.json",
        json_bytes: 6_390,
        json_sha256: "cf620f4fa16400f7e49d16b08fda3979d50f12d245870c0657e3b2e7ebf05081",
    },
    TtsModelSpec {
        id: "en-lessac-medium",
        label: "English · Lessac",
        blurb: "Clear US English neural voice (Piper medium)",
        language: VoiceLanguage::English,
        onnx_filename: "en_US-lessac-medium.onnx",
        json_filename: "en_US-lessac-medium.onnx.json",
        onnx_relpath: "en/en_US/lessac/medium/en_US-lessac-medium.onnx",
        onnx_bytes: 63_201_294,
        onnx_sha256: "5efe09e69902187827af646e1a6e9d269dee769f9877d17b16b1b46eeaaf019f",
        json_relpath: "en/en_US/lessac/medium/en_US-lessac-medium.onnx.json",
        json_bytes: 4_885,
        json_sha256: "efe19c417bed055f2d69908248c6ba650fa135bc868b0e6abb3da181dab690a0",
    },
];

/// Looks up a TTS catalog entry by config ID.
#[must_use]
pub fn tts_model_spec(id: &str) -> Option<&'static TtsModelSpec> {
    TTS_MODELS.iter().find(|spec| spec.id == id)
}

/// Voice for a BCP-47 or POSIX locale (`de-DE`, `de_AT.UTF-8`): German for
/// German, English for everything else and for an unknown locale.
#[must_use]
pub(crate) fn default_tts_model_for_locale(locale: Option<&str>) -> &'static str {
    let language = locale
        .and_then(|tag| tag.split(['-', '_', '.', '@']).next())
        .map(str::to_ascii_lowercase);
    match language.as_deref() {
        Some("de") => GERMAN_TTS_MODEL_ID,
        _ => ENGLISH_TTS_MODEL_ID,
    }
}

/// Voice matching the system language, looked up once per process.
#[must_use]
pub(crate) fn system_default_tts_model() -> &'static str {
    static DEFAULT: OnceLock<&'static str> = OnceLock::new();
    DEFAULT.get_or_init(|| default_tts_model_for_locale(sys_locale::get_locale().as_deref()))
}

/// The voice to use: the user's choice when it is in the catalog, otherwise the
/// voice matching the system language.
#[must_use]
pub fn resolve_tts_model(chosen: Option<&str>) -> &'static str {
    chosen
        .and_then(tts_model_spec)
        .map_or_else(system_default_tts_model, |spec| spec.id)
}

#[cfg(test)]
mod tests {
    use super::{
        ENGLISH_TTS_MODEL_ID, GERMAN_TTS_MODEL_ID, TTS_MODELS, VoiceLanguage,
        default_tts_model_for_locale, resolve_tts_model, system_default_tts_model, tts_model_spec,
    };

    #[test]
    fn catalog_ids_are_unique_and_defaults_resolve() {
        let mut ids: Vec<&str> = TTS_MODELS.iter().map(|s| s.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), TTS_MODELS.len());
        assert!(tts_model_spec(GERMAN_TTS_MODEL_ID).is_some());
        assert!(tts_model_spec(ENGLISH_TTS_MODEL_ID).is_some());
        assert!(tts_model_spec(system_default_tts_model()).is_some());
    }

    #[test]
    fn voices_know_their_language() {
        for spec in TTS_MODELS {
            let expected = if spec.id.starts_with("de-") {
                VoiceLanguage::German
            } else {
                VoiceLanguage::English
            };
            assert_eq!(spec.language, expected, "{}", spec.id);
        }
        let kerstin = tts_model_spec("de-kerstin-medium");
        assert_eq!(kerstin.map(|s| s.label), Some("German · Kerstin"));
        // The default German voice stays Thorsten.
        assert_eq!(GERMAN_TTS_MODEL_ID, "de-thorsten-medium");
    }

    #[test]
    fn german_locales_pick_the_german_voice() {
        for locale in ["de", "de-DE", "de-AT", "de_CH.UTF-8", "DE-de", "de@euro"] {
            assert_eq!(
                default_tts_model_for_locale(Some(locale)),
                GERMAN_TTS_MODEL_ID,
                "{locale}"
            );
        }
    }

    #[test]
    fn other_locales_pick_the_english_voice() {
        for locale in ["en-US", "en_GB.UTF-8", "fr-FR", "dea", "C", "POSIX", ""] {
            assert_eq!(
                default_tts_model_for_locale(Some(locale)),
                ENGLISH_TTS_MODEL_ID,
                "{locale}"
            );
        }
        assert_eq!(default_tts_model_for_locale(None), ENGLISH_TTS_MODEL_ID);
    }

    #[test]
    fn a_chosen_voice_wins_over_the_system_default() {
        assert_eq!(
            resolve_tts_model(Some(GERMAN_TTS_MODEL_ID)),
            GERMAN_TTS_MODEL_ID
        );
        assert_eq!(
            resolve_tts_model(Some(ENGLISH_TTS_MODEL_ID)),
            ENGLISH_TTS_MODEL_ID
        );
        assert_eq!(resolve_tts_model(None), system_default_tts_model());
        assert_eq!(
            resolve_tts_model(Some("removed-voice")),
            system_default_tts_model()
        );
    }
}
