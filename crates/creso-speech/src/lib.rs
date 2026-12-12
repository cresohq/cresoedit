//! Local Whisper STT and Piper neural TTS for CresoEdit.
//!
//! UI-free: downloads models into the app data directory, turns 16 kHz mono
//! PCM into text via whisper.cpp (Metal on macOS), and synthesizes speech via
//! Piper ONNX voices.

mod download;
mod fetch;
mod models;
mod piper;
mod segments;
mod silence;
mod speakable;
mod synthesize;
mod transcribe;
mod tts_download;
mod tts_models;

pub use download::{
    SpeechError, download_model, model_installed, model_path, models_dir, remove_model,
};
pub use models::{DEFAULT_MODEL_ID, SPEECH_MODELS, SpeechModelSpec, model_spec};
pub use speakable::prepare_speakable_text;
pub use synthesize::{TtsAudio, synthesize_text, synthesize_with_spec};
pub use transcribe::{SpeechLanguage, transcribe_i16};
pub use tts_download::{
    download_tts_model, remove_tts_model, tts_json_path, tts_model_installed, tts_models_dir,
    tts_onnx_path, tts_voice_dir,
};
pub use tts_models::{
    ENGLISH_TTS_MODEL_ID, GERMAN_TTS_MODEL_ID, TTS_MODELS, TtsModelSpec, VoiceLanguage,
    default_tts_model_for_locale, resolve_tts_model, system_default_tts_model, tts_model_spec,
};
