//! Local Whisper dictation and the downloads of its models and of the voice of Live.

mod cleanup;
mod download;
mod engine;
mod fetch;
mod gpu;
mod language;
mod models;
mod prompt;
mod segments;
mod silence;
mod transcriber;
mod voice_model;

pub use cleanup::remove_legacy_voices;
pub use download::{SpeechError, download_model, model_installed, model_path, remove_model};
pub use models::{DEFAULT_MODEL_ID, SPEECH_MODELS, SpeechModelSpec, model_spec};
pub use transcriber::{SpeechLanguage, Transcriber};
pub use voice_model::{
    VOICE_MODEL_BYTES, VOICES, VoiceModelFiles, download_voice_model, installed_voice_model,
    remove_voice_model,
};
