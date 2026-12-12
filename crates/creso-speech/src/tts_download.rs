//! Download and verify Piper TTS voices into the app data directory.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::download::SpeechError;
use crate::fetch::{self, Expected, fetch_verified, file_matches};
use crate::tts_models::{TtsModelSpec, tts_model_spec};

const HF_BASE: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/main";

/// Platform directory for installed Piper voices
/// (`~/Library/Application Support/cresoedit/tts-models` on macOS).
#[must_use]
pub(crate) fn tts_models_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("cresoedit")
        .join("tts-models")
}

/// Directory holding both ONNX and JSON for one voice.
#[must_use]
pub(crate) fn tts_voice_dir(spec: &TtsModelSpec) -> PathBuf {
    tts_models_dir().join(spec.id)
}

/// Absolute path for the installed ONNX weights.
#[must_use]
pub(crate) fn tts_onnx_path(spec: &TtsModelSpec) -> PathBuf {
    tts_voice_dir(spec).join(spec.onnx_filename)
}

/// Absolute path for the installed Piper JSON config.
#[must_use]
pub(crate) fn tts_json_path(spec: &TtsModelSpec) -> PathBuf {
    tts_voice_dir(spec).join(spec.json_filename)
}

/// Whether `id` is present on disk with matching sizes for both files.
#[must_use]
pub fn tts_model_installed(id: &str) -> bool {
    let Some(spec) = tts_model_spec(id) else {
        return false;
    };
    let onnx_ok = fs::metadata(tts_onnx_path(spec)).is_ok_and(|meta| meta.len() == spec.onnx_bytes);
    let json_ok = fs::metadata(tts_json_path(spec)).is_ok_and(|meta| meta.len() == spec.json_bytes);
    onnx_ok && json_ok
}

/// Downloads `spec` into the app data voices directory, verifying size and SHA-256 for both files.
///
/// # Errors
/// Returns [`SpeechError`] when the network, disk, or validation fails.
pub fn download_tts_model(spec: &TtsModelSpec) -> Result<PathBuf, SpeechError> {
    let dir = tts_voice_dir(spec);
    fs::create_dir_all(&dir)?;

    let onnx = tts_onnx_path(spec);
    let json = tts_json_path(spec);

    let onnx_expected = Expected {
        bytes: spec.onnx_bytes,
        sha256: spec.onnx_sha256,
        magic: None,
    };
    let json_expected = Expected {
        bytes: spec.json_bytes,
        sha256: spec.json_sha256,
        magic: None,
    };
    let agent = fetch::agent();
    download_file(&agent, spec.onnx_relpath, &onnx, &onnx_expected)?;
    download_file(&agent, spec.json_relpath, &json, &json_expected)?;
    Ok(dir)
}

/// Removes an installed TTS voice directory if present.
///
/// # Errors
/// Returns [`SpeechError`] when an existing directory cannot be deleted.
pub fn remove_tts_model(id: &str) -> Result<(), SpeechError> {
    let Some(spec) = tts_model_spec(id) else {
        return Err(SpeechError::UnknownModel(id.to_owned()));
    };
    let dir = tts_voice_dir(spec);
    match fs::remove_dir_all(&dir) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

fn download_file(
    agent: &ureq::Agent,
    relpath: &str,
    dest: &Path,
    expected: &Expected<'_>,
) -> Result<(), SpeechError> {
    if file_matches(dest, expected)? {
        return Ok(());
    }
    // Earlier versions left this fixed-name file behind when a download failed.
    let _ = fs::remove_file(dest.with_extension("partial"));
    fetch_verified(agent, &format!("{HF_BASE}/{relpath}"), dest, expected)
}

#[cfg(test)]
mod tests {
    use super::{tts_model_installed, tts_models_dir};
    use crate::download::SpeechError;

    #[test]
    fn unknown_tts_model_is_not_installed() {
        assert!(!tts_model_installed("nope"));
        assert!(tts_models_dir().components().any(|c| {
            c.as_os_str()
                .to_str()
                .is_some_and(|s| s.contains("tts-models") || s == "." || s == "cresoedit")
        }));
    }

    #[test]
    fn remove_unknown_tts_model_errors() -> Result<(), Box<dyn std::error::Error>> {
        match super::remove_tts_model("missing-tts") {
            Err(SpeechError::UnknownModel(_)) => Ok(()),
            other => Err(format!("unexpected result: {other:?}").into()),
        }
    }
}
