//! Download and verify Whisper GGML models into the app data directory.

use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest as _, Sha256};
use thiserror::Error;

use crate::models::{SpeechModelSpec, model_spec};

const HF_BASE: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";
const CHUNK: usize = 64 * 1024;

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
    /// Piper failed to load a voice or synthesize speech.
    #[error("speech synthesis failed: {0}")]
    Synthesize(String),
}

/// Platform directory for installed Whisper models
/// (`~/Library/Application Support/cresoedit/speech-models` on macOS).
#[must_use]
pub fn models_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("cresoedit")
        .join("speech-models")
}

/// Absolute path for an installed model file under [`models_dir`].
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

/// Downloads `spec` into [`models_dir`], verifying size, SHA-256, and GGML magic.
///
/// # Errors
/// Returns [`SpeechError`] when the network, disk, or validation fails.
pub fn download_model(spec: &SpeechModelSpec) -> Result<PathBuf, SpeechError> {
    let dir = models_dir();
    fs::create_dir_all(&dir)?;
    let dest = model_path(spec);
    if dest.is_file() && fs::metadata(&dest)?.len() == spec.bytes && verify_file(spec, &dest)? {
        return Ok(dest);
    }

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(600)))
        .build()
        .into();
    let url = format!("{HF_BASE}/{}", spec.filename);
    let mut response = agent
        .get(&url)
        .header("User-Agent", "CresoEdit")
        .call()
        .map_err(Box::new)?;

    let tmp = dest.with_extension("bin.partial");
    let mut file = File::create(&tmp)?;
    let mut reader = response.body_mut().as_reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; CHUNK].into_boxed_slice();
    let mut written = 0_u64;
    let mut magic = [0_u8; 4];
    let mut magic_filled = 0_usize;

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if magic_filled < 4 {
            let take = (4 - magic_filled).min(n);
            let Some(dest_slice) = magic.get_mut(magic_filled..magic_filled + take) else {
                let _ = fs::remove_file(&tmp);
                return Err(SpeechError::Invalid("magic buffer overflow"));
            };
            let Some(src_slice) = buf.get(..take) else {
                let _ = fs::remove_file(&tmp);
                return Err(SpeechError::Invalid("read buffer underflow"));
            };
            dest_slice.copy_from_slice(src_slice);
            magic_filled += take;
            if magic_filled == 4 && !is_whisper_magic(magic) {
                let _ = fs::remove_file(&tmp);
                return Err(SpeechError::Invalid("file is not a GGML Whisper model"));
            }
        }
        written = written.saturating_add(n as u64);
        if written > spec.bytes {
            let _ = fs::remove_file(&tmp);
            return Err(SpeechError::Invalid("download larger than expected"));
        }
        let Some(chunk) = buf.get(..n) else {
            let _ = fs::remove_file(&tmp);
            return Err(SpeechError::Invalid("read buffer underflow"));
        };
        hasher.update(chunk);
        file.write_all(chunk)?;
    }
    file.sync_all()?;
    drop(file);

    if written != spec.bytes {
        let _ = fs::remove_file(&tmp);
        return Err(SpeechError::Invalid("download size mismatch"));
    }
    let digest = format!("{:x}", hasher.finalize());
    if digest != spec.sha256 {
        let _ = fs::remove_file(&tmp);
        return Err(SpeechError::Invalid("SHA-256 checksum mismatch"));
    }
    fs::rename(&tmp, &dest)?;
    Ok(dest)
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

fn verify_file(spec: &SpeechModelSpec, path: &Path) -> Result<bool, SpeechError> {
    let mut file = File::open(path)?;
    let mut magic = [0_u8; 4];
    file.read_exact(&mut magic)?;
    if !is_whisper_magic(magic) {
        return Ok(false);
    }
    let mut hasher = Sha256::new();
    hasher.update(magic);
    let mut buf = vec![0_u8; CHUNK].into_boxed_slice();
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let Some(chunk) = buf.get(..n) else {
            return Err(SpeechError::Invalid("read buffer underflow"));
        };
        hasher.update(chunk);
    }
    Ok(format!("{:x}", hasher.finalize()) == spec.sha256)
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
    fn remove_unknown_model_errors() -> Result<(), Box<dyn std::error::Error>> {
        match super::remove_model("missing-model") {
            Err(SpeechError::UnknownModel(_)) => Ok(()),
            other => Err(format!("unexpected result: {other:?}").into()),
        }
    }
}
