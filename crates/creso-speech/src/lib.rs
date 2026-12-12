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

pub use download::{SpeechError, download_model, model_installed, model_path, remove_model};
pub use models::{DEFAULT_MODEL_ID, SPEECH_MODELS, SpeechModelSpec, model_spec};
pub use speakable::prepare_speakable_text;
pub use synthesize::{TtsAudio, synthesize_text};
pub use transcribe::{SpeechLanguage, transcribe_i16};
pub use tts_download::{download_tts_model, remove_tts_model, tts_model_installed};
pub use tts_models::{TTS_MODELS, TtsModelSpec, VoiceLanguage, resolve_tts_model, tts_model_spec};
