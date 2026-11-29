//! Download and verify Piper TTS voices into the app data directory.

use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest as _, Sha256};

use crate::download::SpeechError;
use crate::tts_models::{TtsModelSpec, tts_model_spec};

const HF_BASE: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/main";
const CHUNK: usize = 64 * 1024;

/// Platform directory for installed Piper voices
/// (`~/Library/Application Support/cresoedit/tts-models` on macOS).
#[must_use]
pub fn tts_models_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("cresoedit")
        .join("tts-models")
}

/// Directory holding both ONNX and JSON for one voice.
#[must_use]
pub fn tts_voice_dir(spec: &TtsModelSpec) -> PathBuf {
    tts_models_dir().join(spec.id)
}

/// Absolute path for the installed ONNX weights.
#[must_use]
pub fn tts_onnx_path(spec: &TtsModelSpec) -> PathBuf {
    tts_voice_dir(spec).join(spec.onnx_filename)
}

/// Absolute path for the installed Piper JSON config.
#[must_use]
pub fn tts_json_path(spec: &TtsModelSpec) -> PathBuf {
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

/// Downloads `spec` into [`tts_models_dir`], verifying size and SHA-256 for both files.
///
/// # Errors
/// Returns [`SpeechError`] when the network, disk, or validation fails.
pub fn download_tts_model(spec: &TtsModelSpec) -> Result<PathBuf, SpeechError> {
    let dir = tts_voice_dir(spec);
    fs::create_dir_all(&dir)?;

    let onnx = tts_onnx_path(spec);
    let json = tts_json_path(spec);

    if onnx.is_file()
        && json.is_file()
        && fs::metadata(&onnx)?.len() == spec.onnx_bytes
        && fs::metadata(&json)?.len() == spec.json_bytes
        && verify_sha256(&onnx, spec.onnx_sha256)?
        && verify_sha256(&json, spec.json_sha256)?
    {
        return Ok(dir);
    }

    download_file(spec.onnx_relpath, &onnx, spec.onnx_bytes, spec.onnx_sha256)?;
    download_file(spec.json_relpath, &json, spec.json_bytes, spec.json_sha256)?;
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
    relpath: &str,
    dest: &Path,
    expected_bytes: u64,
    expected_sha256: &str,
) -> Result<(), SpeechError> {
    if dest.is_file()
        && fs::metadata(dest)?.len() == expected_bytes
        && verify_sha256(dest, expected_sha256)?
    {
        return Ok(());
    }

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(600)))
        .build()
        .into();
    let url = format!("{HF_BASE}/{relpath}");
    let mut response = agent
        .get(&url)
        .header("User-Agent", "CresoEdit")
        .call()
        .map_err(Box::new)?;

    let tmp = dest.with_extension("partial");
    let mut file = File::create(&tmp)?;
    let mut reader = response.body_mut().as_reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; CHUNK].into_boxed_slice();
    let mut written = 0_u64;

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        written = written.saturating_add(n as u64);
        if written > expected_bytes {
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

    if written != expected_bytes {
        let _ = fs::remove_file(&tmp);
        return Err(SpeechError::Invalid("download size mismatch"));
    }
    let digest = format!("{:x}", hasher.finalize());
    if digest != expected_sha256 {
        let _ = fs::remove_file(&tmp);
        return Err(SpeechError::Invalid("SHA-256 checksum mismatch"));
    }
    fs::rename(&tmp, dest)?;
    Ok(())
}

fn verify_sha256(path: &Path, expected: &str) -> Result<bool, SpeechError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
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
    Ok(format!("{:x}", hasher.finalize()) == expected)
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
