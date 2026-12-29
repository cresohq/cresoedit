//! One message on the connection: four bytes with its length (big endian), then JSON.

use std::io;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt as _};

use crate::greeting::Greeting;
use crate::jobs::WorkReport;

/// Longest message, without its attachments. A longer one is refused before it is read.
pub const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
/// All attachments of one message together.
pub const MAX_ATTACHMENT_BYTES: usize = 64 * 1024 * 1024;
/// Attachments of one message.
pub const MAX_ATTACHMENTS: usize = 64;
/// Attachments travel in pieces of this size, so that other messages get in between.
pub(crate) const PIECE_BYTES: usize = 256 * 1024;

const LENGTH_BYTES: usize = 4;

/// Why the other side could not be understood. It ends the connection, never the program.
#[derive(Debug, Error)]
pub enum WireError {
    /// The message is longer than allowed.
    #[error("a message of {0} bytes is too long")]
    TooLong(usize),
    /// The connection ended within a message.
    #[error("the connection ended within a message")]
    CutOff,
    /// The message is not the JSON of a known form.
    #[error("invalid message: {0}")]
    Invalid(#[from] serde_json::Error),
    /// The message is well formed but not allowed here.
    #[error("unexpected message: {0}")]
    Unexpected(&'static str),
    /// The connection failed.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Everything that is said on a connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Frame {
    Hello(Greeting),
    Message {
        body: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attachments: Option<Attachments>,
    },
    /// Part of an attachment of a message that follows: base64 in `data`.
    Piece {
        message: u64,
        attachment: usize,
        data: String,
    },
    /// Client: hand over to me as soon as nothing works, and tell me until then what does.
    HandOver,
    /// Manager: what still works. Nothing: the client may send [`Frame::TakeOver`].
    Waiting(WorkReport),
    /// Client: end now, unless something works again.
    TakeOver,
    /// Client: stop what works, so that I can take over now.
    StopWork,
    /// Why the connection ends.
    Bye {
        reason: Bye,
    },
    /// Sent by a newer program.
    #[serde(other)]
    Unknown,
}

/// The attachments a message had in its pieces before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Attachments {
    pub(crate) message: u64,
    pub(crate) count: usize,
}

/// Why one side ends the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Bye {
    /// The client is too old for this manager.
    UpdateNeeded,
    /// A newer program took over.
    HandedOver,
    /// Only a newer program can take over.
    NotNewer,
    /// The last message was not understood.
    InvalidMessage,
    #[serde(other)]
    Other,
}

/// The bytes of `frame` with their length in front.
pub(crate) fn encode(frame: &Frame) -> Result<Vec<u8>, WireError> {
    let mut bytes = vec![0; LENGTH_BYTES];
    serde_json::to_writer(&mut bytes, frame)?;
    let length = bytes.len() - LENGTH_BYTES;
    if length > MAX_MESSAGE_BYTES {
        return Err(WireError::TooLong(length));
    }
    let prefix = u32::try_from(length)
        .map_err(|_| WireError::TooLong(length))?
        .to_be_bytes();
    if let Some(start) = bytes.first_chunk_mut() {
        *start = prefix;
    }
    Ok(bytes)
}

/// The next message, or `None` when the other side closed the connection after a whole one.
pub(crate) async fn read<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Option<Frame>, WireError> {
    let mut prefix = Vec::with_capacity(LENGTH_BYTES);
    read_up_to(reader, LENGTH_BYTES, &mut prefix).await?;
    if prefix.is_empty() {
        return Ok(None);
    }
    let prefix = prefix.first_chunk().ok_or(WireError::CutOff)?;
    let length = usize::try_from(u32::from_be_bytes(*prefix)).unwrap_or(usize::MAX);
    if length > MAX_MESSAGE_BYTES {
        return Err(WireError::TooLong(length));
    }
    // Grows with what arrives: an announced length alone takes no memory.
    let mut bytes = Vec::new();
    read_up_to(reader, length, &mut bytes).await?;
    if bytes.len() < length {
        return Err(WireError::CutOff);
    }
    Ok(Some(serde_json::from_slice(&bytes)?))
}

/// Reads `length` bytes, or fewer when the connection ends before.
async fn read_up_to<R: AsyncRead + Unpin>(
    reader: &mut R,
    length: usize,
    bytes: &mut Vec<u8>,
) -> io::Result<()> {
    let limit = u64::try_from(length).map_err(io::Error::other)?;
    match reader.take(limit).read_to_end(bytes).await {
        // How Windows reports that the other side closed its pipe.
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        result => result.map(drop),
    }
}

#[cfg(test)]
mod tests;
