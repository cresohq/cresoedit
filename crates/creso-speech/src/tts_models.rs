//! Downloadable Piper neural TTS voice catalog.

/// Metadata for a downloadable on-device Piper voice (ONNX + JSON config).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TtsModelSpec {
    /// Stable ID used in config and on disk.
    pub id: &'static str,
    /// Short label for settings UI.
    pub label: &'static str,
    /// One-line guidance for users picking a voice.
    pub blurb: &'static str,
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

/// Default TTS voice when the user has not chosen one yet.
pub const DEFAULT_TTS_MODEL_ID: &str = "de-thorsten-medium";

/// Voices offered in Settings → Speech → Read aloud.
pub const TTS_MODELS: &[TtsModelSpec] = &[
    TtsModelSpec {
        id: "de-thorsten-medium",
        label: "German · Thorsten",
        blurb: "Natural German neural voice (Piper medium)",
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
        id: "en-lessac-medium",
        label: "English · Lessac",
        blurb: "Clear US English neural voice (Piper medium)",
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

#[cfg(test)]
mod tests {
    use super::{DEFAULT_TTS_MODEL_ID, TTS_MODELS, tts_model_spec};

    #[test]
    fn catalog_ids_are_unique_and_default_resolves() {
        let mut ids: Vec<&str> = TTS_MODELS.iter().map(|s| s.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), TTS_MODELS.len());
        assert!(tts_model_spec(DEFAULT_TTS_MODEL_ID).is_some());
    }
}
