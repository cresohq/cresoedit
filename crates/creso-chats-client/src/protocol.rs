//! How a client and the chat logic talk: numbered requests one way, numbered batches of changes
//! the other way. Everything here is plain data and can be written as JSON.
//!
//! A batch carries what changed since the batch before it, and the answers that belong to it. A
//! client that misses a number asks for a new first state ([`ToLogic::Again`]). The logic only
//! sends a few batches ahead of [`ToLogic::Got`]; what changes meanwhile goes into the next one,
//! so a slow client gets fewer, larger steps.

mod change;
mod command;
mod computer;
mod editor;
mod import;
mod phone;
#[cfg(test)]
mod tests;

use creso_remote::EditorSays;
use serde::{Deserialize, Serialize};

pub use change::{
    Change, ChatChange, CreditsInfo, HoldsUp, LimitLift, LimitResetAccount, MessageUpdate,
    ProjectChange, RestoringChat,
};
pub use command::{
    Answer, ChatAction, Command, Env, OwnStart, RewindTurns, RewoundPrompt, SendMode, SignInCode,
    StartChat, StartTarget, Thinking, Transcript, TurnEnd, UnattendedChat,
};
pub use computer::{
    AboutComputer, AwayProject, COMPUTER_PROTOCOL, Enters, FromComputer, SpokenVersion, ToComputer,
    Versions, Welcome,
};
pub use editor::{
    ChatSettings, EditorAnswer, EditorChange, EditorState, ForEditor, FromLogic, OfferedServer,
    OfferedServers, Question, SetupAnswer, SetupQuestion,
};
pub use import::{
    ExternalChatCandidate, ExternalChatKey, ExternalChatScan, ExternalProject, ImportChatsReport,
    ImportCommand, ImportedChatRecord, UndoImportChat, UndoImportReport,
};

pub use phone::{PhoneCommand, PhoneLook, PhonePairing, PhoneStatus};

use crate::words::ChatError;

/// Batches the logic sends ahead of the last one the client confirmed.
pub const BATCHES_AHEAD: u64 = 2;

/// The most requests a client may have open. More are refused before they are sent.
pub const OPEN_REQUESTS: usize = 1024;

/// What a client says.
#[expect(
    clippy::large_enum_variant,
    reason = "nearly everything a client says is a request"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToLogic {
    /// Do this. The answer names `number`.
    Request { number: u64, command: Command },
    /// The client has everything up to this batch.
    Got(u64),
    /// The client lost a batch after this one: it needs a new first state.
    Again(u64),
    /// What an editor tells about itself that changed.
    Editor(Vec<EditorChange>),
    /// The same from a program in a terminal, before anything else: it shows chats, but does
    /// nothing an editor does. The logic follows it only while no editor is open.
    Terminal(Vec<EditorChange>),
    /// The answer to [`ForEditor::Ask`].
    Answer { number: u64, answer: EditorAnswer },
    /// What the editor says to the phone of [`ForEditor::Phone`].
    Phone { number: u64, says: EditorSays },
}

/// What the logic says: everything that changed since the batch before.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Batch {
    /// Counts up by one per batch and client.
    pub number: u64,
    /// The changes start from nothing: forget what was known.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<Change>,
    /// Answers to requests. The changes of a request are in the same batch or an earlier one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<Reply>,
}

/// The answer to a request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    /// The number of the request.
    pub request: u64,
    pub outcome: Outcome,
}

/// What became of a request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The changes are here. The answer follows once they are saved.
    Taken,
    Done(Answer),
    /// Not done, for a reason the logic knows.
    Refused(ChatError),
    /// It went wrong, in the words of the agent or the system.
    Failed(String),
}

impl Outcome {
    /// The outcome as a result: the answer, or why there is none. `None` while the answer is to
    /// come.
    #[must_use]
    pub fn into_result(self) -> Option<Result<Answer, ChatError>> {
        match self {
            Self::Taken => None,
            Self::Done(answer) => Some(Ok(answer)),
            Self::Refused(error) => Some(Err(error)),
            Self::Failed(message) => Some(Err(ChatError::Message(message))),
        }
    }
}

impl From<Result<Answer, ChatError>> for Outcome {
    fn from(result: Result<Answer, ChatError>) -> Self {
        match result {
            Ok(answer) => Self::Done(answer),
            Err(ChatError::Message(message)) => Self::Failed(message),
            Err(error) => Self::Refused(error),
        }
    }
}
