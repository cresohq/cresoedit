//! Download and verify Whisper GGML models into the app data directory.

use std::fs;
use std::io;
use std::path::PathBuf;

use thiserror::Error;

use crate::fetch::{self, Expected, fetch_verified, file_matches};
use crate::models::{SpeechModelSpec, model_spec};

const HF_BASE: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";

/// Whisper.cpp writes file magics as little-endian `u32` fourCCs ("ggml", "ggmf", "ggjt", …).
const fn is_whisper_magic(bytes: [u8; 4]) -> bool {
    let magic = u32::from_le_bytes(bytes);
    matches!(
        magic,
        0x6767_6d6c | // ggml
        0x6767_6d66 | // ggmf
        0x6767_6a74 | // ggjt
        0x6767_6a61 | // ggja
        0x6767_6a62 | // ggjb
        0x6767_6a63 // ggjc
    )
}

/// Failures while downloading, verifying, or locating speech models.
#[derive(Debug, Error)]
pub enum SpeechError {
    /// Unknown model id from config or UI.
    #[error("unknown speech model `{0}`")]
    UnknownModel(String),
    /// HTTPS download failed.
    #[error("speech model download failed: {0}")]
    Download(#[from] Box<ureq::Error>),
    /// Local filesystem error.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// Downloaded bytes failed size, checksum, or magic checks.
    #[error("speech model validation failed: {0}")]
    Invalid(&'static str),
    /// Whisper.cpp failed to load the model or run recognition.
    #[error("speech recognition failed: {0}")]
    Transcribe(String),
}

/// Platform directory for installed Whisper models
/// (`~/Library/Application Support/cresoedit/speech-models` on macOS,
/// `~/.local/share/cresoedit/speech-models` on Linux, `%APPDATA%\cresoedit\speech-models` on
/// Windows, and the profile folder of a Windows debug build started with `CRESO_DEBUG_PROFILE`).
#[must_use]
pub(crate) fn models_dir() -> PathBuf {
    creso_core::paths::app_data_dir().join("speech-models")
}

/// Absolute path for an installed model file under `models_dir`.
#[must_use]
pub fn model_path(spec: &SpeechModelSpec) -> PathBuf {
    models_dir().join(spec.filename)
}

/// Whether `id` is present on disk with a matching size.
#[must_use]
pub fn model_installed(id: &str) -> bool {
    let Some(spec) = model_spec(id) else {
        return false;
    };
    fs::metadata(model_path(spec)).is_ok_and(|meta| meta.len() == spec.bytes)
}

/// Downloads `spec` into the app data models directory, verifying size, SHA-256, and GGML magic.
///
/// # Errors
/// Returns [`SpeechError`] when the network, disk, or validation fails.
pub fn download_model(spec: &SpeechModelSpec) -> Result<PathBuf, SpeechError> {
    let dir = models_dir();
    fs::create_dir_all(&dir)?;
    let dest = model_path(spec);
    let expected = expected(spec);
    if file_matches(&dest, &expected)? {
        return Ok(dest);
    }
    // Earlier versions left this fixed-name file behind when a download failed.
    let _ = fs::remove_file(dest.with_extension("bin.partial"));

    let url = format!("{HF_BASE}/{}", spec.filename);
    fetch_verified(&fetch::agent(), &url, &dest, &expected)?;
    Ok(dest)
}

const fn expected(spec: &SpeechModelSpec) -> Expected<'_> {
    Expected {
        bytes: spec.bytes,
        sha256: spec.sha256,
        magic: Some(is_whisper_magic),
    }
}

/// Removes an installed model file if present.
///
/// # Errors
/// Returns [`SpeechError::Io`] when an existing file cannot be deleted.
pub fn remove_model(id: &str) -> Result<(), SpeechError> {
    let Some(spec) = model_spec(id) else {
        return Err(SpeechError::UnknownModel(id.to_owned()));
    };
    match fs::remove_file(model_path(spec)) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::{SpeechError, is_whisper_magic, model_installed};
    use crate::models::SPEECH_MODELS;

    #[test]
    fn unknown_model_is_not_installed() {
        assert!(!model_installed("nope"));
    }

    #[test]
    fn accepts_little_endian_ggml_fourcc() {
        // On-disk bytes for GGML_FILE_MAGIC 0x67676d6c ("ggml").
        assert!(is_whisper_magic([0x6c, 0x6d, 0x67, 0x67]));
        assert!(!is_whisper_magic(*b"ggml"));
        assert_ne!(SPEECH_MODELS.len(), 0);
    }

    #[test]
    fn models_stay_in_the_platform_data_folder() {
        // A Windows debug build with `CRESO_DEBUG_PROFILE` keeps them in that profile instead.
        if std::env::var_os("CRESO_DEBUG_PROFILE").is_some() {
            return;
        }
        let expected = dirs::data_dir().map(|data| data.join("cresoedit").join("speech-models"));
        assert_eq!(Some(super::models_dir()), expected);
    }

    #[test]
    fn remove_unknown_model_errors() -> Result<(), Box<dyn std::error::Error>> {
        match super::remove_model("missing-model") {
            Err(SpeechError::UnknownModel(_)) => Ok(()),
            other => Err(format!("unexpected result: {other:?}").into()),
        }
    }
}
