//! Live: talking to the agent of a chat from the phone app. The call sends what the user says as
//! chat messages and speaks the replies. Its voice also reads single replies aloud
//! ([`LiveCalls::read_aloud`]).
//!
//! The phone records and plays audio, and recognizes speech; the computer writes it down again when it
//! has a Whisper model. Everything in between happens here: what happens in the chat, the split of a
//! reply into spoken sentences, the voice, and the questions whether the agent may do something.

mod answer;
mod call;
mod chat;
mod ear;
mod phrases;
mod read_aloud;
mod risk;
mod script;
mod session;
mod speakable;
mod spoken_language;
#[cfg(test)]
mod test_desk;
mod voice;

pub use ear::SpeechModel;
pub use read_aloud::{Listener, PlaybackProgress, ReadingEnd, SAMPLE_RATE};
pub use risk::{AnswerBy, answer_by, option_of};
pub use session::{CallSetup, LiveCalls, refuse};
pub use voice::{
    VOICE_CLI_ARG, VoiceEngine, VoiceError, run_voice_guard_if_requested, voice_program,
};
