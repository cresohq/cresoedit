//! Messages of reading a chat reply aloud on the phone:
//! `GET /api/v1/workspaces/{id}/chats/{id}/messages/{id}/read-aloud`.
//!
//! The desktop speaks, the phone plays: binary messages carry the sound (24 kHz, 16-bit
//! little-endian, mono), and one [`ReadAloudEnded`] as JSON says how it ended. The phone stops it
//! by closing the connection.

use async_channel::Sender;
use serde::{Deserialize, Serialize};

/// Why a reply is not read any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadAloudReason {
    /// Everything was read.
    Done,
    /// Something else is read or said now.
    Stopped,
    /// It cannot be read; the message says why.
    Failed,
}

/// The last message of the connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadAloudEnded {
    /// How it ended.
    pub reason: ReadAloudReason,
    /// What the user should know, for [`ReadAloudReason::Failed`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl ReadAloudEnded {
    /// It cannot be read because of `message`.
    #[must_use]
    pub fn failed(message: impl Into<String>) -> Self {
        Self {
            reason: ReadAloudReason::Failed,
            message: Some(message.into()),
        }
    }
}

/// Where the next sound starts in the reply, so the phone can resume after pausing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadAloudAt {
    /// 0-based index of the first sentence in the next passage.
    pub at: usize,
    /// Relative spoken length of each sentence in that passage.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weights: Vec<usize>,
    /// How fast the passage is spoken, in percent: tells how much sound it will have, about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tempo: Option<u16>,
}

/// What the desktop sends to the phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadAloudFrame {
    /// Where the next sound starts.
    At(ReadAloudAt),
    /// More sound.
    Sound(Vec<u8>),
    /// Nothing follows.
    Ended(ReadAloudEnded),
}

/// A phone that wants to hear a reply. Its connection is gone when `outgoing` is closed.
#[derive(Debug, Clone)]
pub struct ReadAloudCaller {
    /// Markdown text of the reply.
    pub text: String,
    /// First sentence to read (0-based).
    pub from: usize,
    /// Frames for the phone.
    pub outgoing: Sender<ReadAloudFrame>,
}

impl PartialEq for ReadAloudCaller {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.from == other.from
            && self.outgoing.same_channel(&other.outgoing)
    }
}

impl Eq for ReadAloudCaller {}
