//! Messages between a client and the chat manager, on the connection of `creso-manager`.
//!
//! That connection limits a message to a few megabytes and lets short ones overtake attachments.
//! Here a message has no limit and arrives in its place: long ones travel in numbered parts, and
//! what does not fit at the moment waits here.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use creso_manager::{Message, SendError, Sender, WireError};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::warn;

/// Longer messages travel as attachments, which let short ones of others through.
const SHORT_BYTES: usize = 64 * 1024;
/// The size of a part, so that a few of them fit into what the connection keeps.
const PART_BYTES: usize = 16 * 1024 * 1024;
/// More than this never waits: the other side does not read any more.
const MOST_WAITING_BYTES: usize = 512 * 1024 * 1024;

/// One part, in front of its bytes if it has some.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Head {
    /// Counts up by one per part.
    n: u64,
    /// More parts of the same message follow.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    more: bool,
    /// The message itself, when it is short.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    m: Option<Value>,
}

/// Why nothing goes through any more.
#[derive(Debug)]
pub enum LineError {
    /// The connection has ended.
    Closed,
    /// The other side does not keep up at all.
    Stuck,
    /// A message could not be written or read. Another version may be on the other side.
    NotUnderstood(String),
    /// This message cannot be sent, for example because of a path that is no text. The next ones
    /// can.
    Unsayable(String),
}

impl std::fmt::Display for LineError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Closed => formatter.write_str("the connection has ended"),
            Self::Stuck => formatter.write_str("the other side does not read"),
            Self::NotUnderstood(detail) => write!(formatter, "not understood: {detail}"),
            Self::Unsayable(detail) => write!(formatter, "cannot be sent: {detail}"),
        }
    }
}

impl std::error::Error for LineError {}

/// The sending half of one connection.
#[derive(Debug)]
pub struct Outgoing {
    sender: Sender,
    next: u64,
    waiting: VecDeque<(Head, Option<Arc<[u8]>>)>,
    waiting_bytes: usize,
}

impl Outgoing {
    #[must_use]
    pub const fn new(sender: Sender) -> Self {
        Self {
            sender,
            next: 0,
            waiting: VecDeque::new(),
            waiting_bytes: 0,
        }
    }

    /// Sends `message`, now or once there is room. Never waits.
    ///
    /// # Errors
    /// [`LineError::Unsayable`] for a message that cannot be sent. With any other error the
    /// connection is of no use any more.
    pub fn send(&mut self, message: &impl Serialize) -> Result<(), LineError> {
        let not_written = |err: serde_json::Error| LineError::Unsayable(err.to_string());
        let bytes = serde_json::to_vec(message).map_err(not_written)?;
        if bytes.len() <= SHORT_BYTES {
            let body = serde_json::from_slice(&bytes).map_err(not_written)?;
            self.add(false, Some(body), None);
        } else {
            let mut parts = bytes.chunks(PART_BYTES).peekable();
            while let Some(part) = parts.next() {
                self.add(parts.peek().is_some(), None, Some(Arc::from(part)));
            }
        }
        self.flush()
    }

    /// Whether nothing waits here.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    fn add(&mut self, more: bool, m: Option<Value>, bytes: Option<Arc<[u8]>>) {
        self.waiting_bytes += bytes.as_ref().map_or(SHORT_BYTES, |bytes| bytes.len());
        let n = self.next;
        self.next += 1;
        self.waiting.push_back((Head { n, more, m }, bytes));
    }

    /// Sends what waits. Call it when the connection has room again.
    ///
    /// # Errors
    /// As [`Self::send`].
    pub fn flush(&mut self) -> Result<(), LineError> {
        while let Some((head, bytes)) = self.waiting.front() {
            let size = bytes.as_ref().map_or(SHORT_BYTES, |bytes| bytes.len());
            let head = serde_json::to_value(head)
                .map_err(|err| LineError::NotUnderstood(err.to_string()))?;
            match self.sender.send_with(head, bytes.iter().cloned().collect()) {
                Ok(()) => {
                    self.waiting_bytes = self.waiting_bytes.saturating_sub(size);
                    self.waiting.pop_front();
                }
                Err(SendError::Full) if self.waiting_bytes > MOST_WAITING_BYTES => {
                    return Err(LineError::Stuck);
                }
                Err(SendError::Full) => return Ok(()),
                Err(SendError::Closed) => return Err(LineError::Closed),
                Err(SendError::Invalid(err)) => return Err(invalid(&err)),
            }
        }
        Ok(())
    }
}

fn invalid(err: &WireError) -> LineError {
    LineError::NotUnderstood(err.to_string())
}

/// The receiving half of one connection: puts everything into its order again.
#[derive(Debug, Default)]
pub struct Incoming {
    next: u64,
    early: BTreeMap<u64, (Head, Vec<Vec<u8>>)>,
    parts: Vec<u8>,
}

impl Incoming {
    /// Takes what arrived and returns the messages that are complete now, in their order.
    ///
    /// # Errors
    /// When the other side says something this one does not know. The connection is of no use then,
    /// because what follows may count on it.
    pub fn take<T: DeserializeOwned>(&mut self, message: Message) -> Result<Vec<T>, LineError> {
        let not_read = |err: serde_json::Error| {
            warn!(%err, "Got a message that is not understood");
            LineError::NotUnderstood(err.to_string())
        };
        let head: Head = serde_json::from_value(message.body).map_err(not_read)?;
        self.early.insert(head.n, (head, message.attachments));
        let mut complete = Vec::new();
        while let Some((head, attachments)) = self.early.remove(&self.next) {
            self.next += 1;
            if let Some(body) = head.m {
                complete.push(serde_json::from_value(body).map_err(not_read)?);
                continue;
            }
            for bytes in attachments {
                if self.parts.is_empty() {
                    self.parts = bytes;
                } else {
                    self.parts.extend_from_slice(&bytes);
                }
            }
            if !head.more {
                let bytes = std::mem::take(&mut self.parts);
                complete.push(serde_json::from_slice(&bytes).map_err(not_read)?);
            }
        }
        Ok(complete)
    }
}

#[cfg(test)]
mod tests {
    use super::{Head, Incoming, LineError, Message};

    fn part(head: &Head, bytes: Option<&str>) -> Message {
        Message {
            body: serde_json::to_value(head).unwrap_or_default(),
            attachments: bytes.iter().map(|text| text.as_bytes().to_vec()).collect(),
        }
    }

    #[test]
    fn messages_arrive_in_order_although_short_ones_overtake() -> Result<(), LineError> {
        let head = |n, more, m: Option<&str>| Head {
            n,
            more,
            m: m.map(Into::into),
        };
        let mut incoming = Incoming::default();
        let first = part(&head(0, false, Some("first")), None);
        assert_eq!(incoming.take::<String>(first)?, ["first"]);
        let last = part(&head(3, false, Some("last")), None);
        assert_eq!(incoming.take::<String>(last)?, [] as [&str; 0]);
        let start = part(&head(1, true, None), Some("\"in two"));
        assert_eq!(incoming.take::<String>(start)?, [] as [&str; 0]);
        let end = part(&head(2, false, None), Some(" parts\""));
        assert_eq!(incoming.take::<String>(end)?, ["in two parts", "last"]);
        let unknown = part(&head(4, false, Some("text")), None);
        assert!(incoming.take::<u32>(unknown).is_err());
        Ok(())
    }
}
