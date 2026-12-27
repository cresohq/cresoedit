//! Live: a spoken conversation between the phone app and an agent that knows every project.
//! Its voice also reads single replies of normal chats aloud ([`LiveCalls::read_aloud`]).
//!
//! The phone records and plays audio, and recognizes speech; the computer writes it down again when it
//! has a Whisper model. Everything in between happens here: the agent
//! session with its tools, the split of its reply into spoken sentences, the voice, and the
//! questions whether another agent may do something.

mod answer;
mod brief;
mod call;
mod ear;
mod phrases;
mod projects;
mod read_aloud;
mod risk;
mod session;
mod speakable;
mod spoken_language;
#[cfg(test)]
mod test_desk;
mod tools;
mod voice;
mod watch;

pub use answer::{Answer, parse_answer};
pub use ear::SpeechModel;
pub use projects::{ProjectPolicy, ProjectProblem, create_project, project_to_add};
pub use read_aloud::{Listener, ReadingEnd, SAMPLE_RATE};
pub use risk::{AnswerBy, answer_by, option_of};
pub use session::{CallSetup, LiveCalls, refuse};
pub use speakable::{Piece, Speakable};
pub use voice::{
    VOICE_CLI_ARG, VoiceEngine, VoiceError, run_voice_guard_if_requested, voice_program,
};
