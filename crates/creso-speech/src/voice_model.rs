//! The downloadable voice of Live: Qwen3-TTS 0.6B with its audio decoder, both as GGUF files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::download::{SpeechError, prepare_dir};
use crate::fetch::{self, Expected, fetch_verified, file_matches};

/// Pinned revision of the model files.
const VOICE_BASE: &str = "https://huggingface.co/Serveurperso/Qwen3-TTS-GGUF/resolve/b7ee2e8c7459c3bea99da23e3d178125a7d1713c";

/// Voices of the model, the default first.
pub const VOICES: &[&str] = &[
    "serena", "vivian", "sohee", "ono_anna", "ryan", "aiden", "eric", "dylan", "uncle_fu",
];

struct VoiceFile {
    name: &'static str,
    bytes: u64,
    sha256: &'static str,
}

/// The smaller Q4 file garbles about every fourth short sentence.
const TALKER: VoiceFile = VoiceFile {
    name: "qwen-talker-0.6b-customvoice-Q8_0.gguf",
    bytes: 968_588_544,
    sha256: "4eb38675c736ed6ac72012846ac8d6ef80e5af8bc05726870f0b3a6569588519",
};

const CODEC: VoiceFile = VoiceFile {
    name: "qwen-tokenizer-12hz-Q8_0.gguf",
    bytes: 291_150_624,
    sha256: "1883beeed99348fc35e23dd225e9082f93f6f8c109330a33d935baa8acdbfd94",
};

/// Files of earlier versions, which only take room.
const OUTDATED: &[&str] = &["qwen-talker-0.6b-customvoice-Q4_K_M.gguf"];

/// Download size of the voice in bytes.
pub const VOICE_MODEL_BYTES: u64 = TALKER.bytes + CODEC.bytes;

/// Where the files of an installed voice are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceModelFiles {
    /// The model that turns text into audio tokens.
    pub talker: PathBuf,
    /// The model that turns audio tokens into sound.
    pub codec: PathBuf,
}

fn voice_dir() -> PathBuf {
    creso_core::paths::app_data_dir().join("voice-models")
}

/// The installed voice, or `None` when a file is missing or incomplete.
#[must_use]
pub fn installed_voice_model() -> Option<VoiceModelFiles> {
    installed_in(&voice_dir())
}

fn installed_in(dir: &Path) -> Option<VoiceModelFiles> {
    let find = |file: &VoiceFile| {
        let path = dir.join(file.name);
        let complete = fs::metadata(&path).is_ok_and(|meta| meta.len() == file.bytes);
        complete.then_some(path)
    };
    Some(VoiceModelFiles {
        talker: find(&TALKER)?,
        codec: find(&CODEC)?,
    })
}

/// Downloads the voice and verifies the size and SHA-256 of both files.
///
/// # Errors
/// Returns [`SpeechError`] when the network, disk, or validation fails.
pub fn download_voice_model() -> Result<(), SpeechError> {
    let dir = voice_dir();
    prepare_dir(&dir)?;
    let agent = fetch::agent();
    // The small file first: without a connection or room, that shows early.
    for file in [&CODEC, &TALKER] {
        let expected = Expected {
            bytes: file.bytes,
            sha256: file.sha256,
            magic: Some(|magic| &magic == b"GGUF"),
        };
        let dest = dir.join(file.name);
        if !file_matches(&dest, &expected)? {
            fetch_verified(
                &agent,
                &format!("{VOICE_BASE}/{}", file.name),
                &dest,
                &expected,
            )?;
        }
    }
    remove_files(&dir, OUTDATED)
}

/// Removes the voice.
///
/// # Errors
/// Returns [`SpeechError::Io`] when an existing file cannot be deleted.
pub fn remove_voice_model() -> Result<(), SpeechError> {
    remove_from(&voice_dir())
}

fn remove_from(dir: &Path) -> Result<(), SpeechError> {
    remove_files(dir, &[TALKER.name, CODEC.name])?;
    remove_files(dir, OUTDATED)
}

fn remove_files(dir: &Path, names: &[&str]) -> Result<(), SpeechError> {
    for name in names {
        match fs::remove_file(dir.join(name)) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err.into()),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::{CODEC, OUTDATED, TALKER, installed_in, remove_from};

    #[test]
    fn a_voice_counts_only_when_both_files_are_complete() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        // Sparse files: they take no room.
        File::create(dir.path().join(TALKER.name))?.set_len(TALKER.bytes)?;
        assert_eq!(installed_in(dir.path()), None);
        let codec = File::create(dir.path().join(CODEC.name))?;
        codec.set_len(CODEC.bytes - 1)?;
        assert_eq!(installed_in(dir.path()), None);
        codec.set_len(CODEC.bytes)?;
        assert!(installed_in(dir.path()).is_some());
        for name in OUTDATED {
            File::create(dir.path().join(name))?;
        }
        remove_from(dir.path())?;
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 0);
        remove_from(dir.path())?;
        Ok(())
    }
}
