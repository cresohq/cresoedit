//! Local Whisper dictation and model downloads for CresoEdit.

mod cleanup;
mod download;
mod fetch;
mod models;
mod segments;
mod silence;
mod transcribe;

pub use cleanup::remove_legacy_voices;
pub use download::{SpeechError, download_model, model_installed, model_path, remove_model};
pub use models::{DEFAULT_MODEL_ID, SPEECH_MODELS, SpeechModelSpec, model_spec};
pub use transcribe::{SpeechLanguage, transcribe_i16};
