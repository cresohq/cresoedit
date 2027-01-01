//! Dictation of the phone app: this computer writes down what the phone recorded, with the Whisper
//! model, vocabulary, and language of its own dictation.

use serde::{Deserialize, Serialize};

use crate::relay::Pcm;
use crate::reply::Reply;

/// Longest recording, as the phone is told.
pub(crate) const DICTATION_SECONDS: usize = 10 * 60;
/// Bytes of a second of sound: 16 kHz mono with 16 bits.
pub(crate) const DICTATION_BYTES_PER_SECOND: usize = 16_000 * 2;
/// Most sound of one recording, with a little to spare.
pub(crate) const DICTATION_BODY_LIMIT: usize =
    (DICTATION_SECONDS + 10) * DICTATION_BYTES_PER_SECOND;

/// What the phone needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dictation {
    /// The user started to speak: load the model.
    Prepare,
    /// Write down this sound: 16 kHz mono, 16 bits, little endian, without a header.
    WriteDown(Pcm),
}

/// Why nothing was written down.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DictationError {
    /// No `CresoEdit` is open.
    NotOpen,
    /// No Whisper model is downloaded.
    NoModel,
    /// The first model is still being downloaded.
    Downloading,
    /// Whisper failed.
    Failed(String),
}

impl DictationError {
    /// Name of the reason for the app.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NotOpen => "not_open",
            Self::NoModel => "no_model",
            Self::Downloading => "downloading",
            Self::Failed(_) => "failed",
        }
    }

    /// Message shown on the phone.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::NotOpen => {
                "CresoEdit is closed on the computer. Open it there to dictate.".to_owned()
            }
            Self::NoModel => "To dictate, download a Whisper model in CresoEdit on the computer: \
                              Settings → Speech → Whisper models."
                .to_owned(),
            Self::Downloading => {
                "CresoEdit is still downloading the Whisper model. Try again in a moment."
                    .to_owned()
            }
            Self::Failed(reason) => {
                format!("The computer could not write down the recording: {reason}")
            }
        }
    }
}

/// The text, which is empty after [`Dictation::Prepare`] and for a silent recording.
pub type DictationReply = Reply<Result<String, DictationError>>;

/// Answer of `POST /api/v1/dictation`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictationResponse {
    /// What the user said. Empty when nothing was understood.
    pub text: String,
}
