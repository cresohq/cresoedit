//! Downloadable Whisper GGML model catalog.

/// Metadata for a downloadable on-device Whisper model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpeechModelSpec {
    /// Stable ID used in config and on disk (`ggml-{id}.bin`).
    pub id: &'static str,
    /// Short label for settings UI.
    pub label: &'static str,
    /// One-line guidance for users picking a size.
    pub blurb: &'static str,
    /// Hugging Face file name under `ggerganov/whisper.cpp`.
    pub filename: &'static str,
    /// Exact content length in bytes (from the Hub).
    pub bytes: u64,
    /// Lowercase hex SHA-256 of the file.
    pub sha256: &'static str,
}

impl SpeechModelSpec {
    /// Approximate size label for the settings row.
    #[must_use]
    pub fn size_label(&self) -> String {
        let mb = self.bytes / (1024 * 1024);
        format!("{mb} MB")
    }
}

/// Default local model when the user has not chosen one yet.
pub const DEFAULT_MODEL_ID: &str = "base-q5_1";

/// Models offered in Settings → Speech, lightest first.
pub const SPEECH_MODELS: &[SpeechModelSpec] = &[
    SpeechModelSpec {
        id: "tiny-q5_1",
        label: "Tiny",
        blurb: "Fastest, lightest — okay for short prompts",
        filename: "ggml-tiny-q5_1.bin",
        bytes: 32_152_673,
        sha256: "818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7",
    },
    SpeechModelSpec {
        id: "base-q5_1",
        label: "Base",
        blurb: "Recommended balance of quality and speed",
        filename: "ggml-base-q5_1.bin",
        bytes: 59_707_625,
        sha256: "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898",
    },
    SpeechModelSpec {
        id: "small-q5_1",
        label: "Small",
        blurb: "Good for German and English technical dictation",
        filename: "ggml-small-q5_1.bin",
        bytes: 190_085_487,
        sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
    },
    SpeechModelSpec {
        id: "large-v3-turbo-q5_0",
        label: "Large Turbo",
        blurb: "Most accurate, also with mixed languages — needs a fast computer",
        filename: "ggml-large-v3-turbo-q5_0.bin",
        bytes: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
    },
];

/// Looks up a catalog entry by config ID.
#[must_use]
pub fn model_spec(id: &str) -> Option<&'static SpeechModelSpec> {
    SPEECH_MODELS.iter().find(|spec| spec.id == id)
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_MODEL_ID, SPEECH_MODELS, model_spec};

    #[test]
    fn catalog_ids_are_unique_and_default_resolves() {
        let mut ids: Vec<&str> = SPEECH_MODELS.iter().map(|s| s.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), SPEECH_MODELS.len());
        assert!(model_spec(DEFAULT_MODEL_ID).is_some());
    }
}
