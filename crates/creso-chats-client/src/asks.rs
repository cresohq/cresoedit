//! An agent needs an answer while no program shows its chat.

use std::path::PathBuf;

use creso_core::launch::ChatLink;

/// Who asks, and what opens the chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentAsks {
    pub chat: ChatLink,
    pub title: String,
    /// The program that shows chats. Its argument for the chat is [`ChatLink::argument`].
    pub program: PathBuf,
}

/// Tells the user. It may block, and the user is told no longer once what it returns is dropped.
pub type TellAsks = fn(&AgentAsks) -> Option<Box<dyn Send>>;
