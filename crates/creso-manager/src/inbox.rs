//! Puts the pieces of attachments together again, within limits.

use std::collections::HashMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

use crate::wire::{Attachments, MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS, WireError};

/// Messages whose pieces may arrive at the same time. This program sends one after the other.
const MAX_OPEN: usize = 4;

/// Something the other side said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// What it said.
    pub body: Value,
    /// The attachments that came with it.
    pub attachments: Vec<Vec<u8>>,
}

/// Attachments that have not arrived completely.
#[derive(Debug, Default)]
pub(crate) struct Inbox {
    open: HashMap<u64, Vec<Vec<u8>>>,
    bytes: usize,
}

impl Inbox {
    /// Keeps one piece. The limits hold for all pieces kept together.
    pub(crate) fn piece(
        &mut self,
        message: u64,
        attachment: usize,
        data: &str,
    ) -> Result<(), WireError> {
        let data = STANDARD
            .decode(data)
            .map_err(|_| WireError::Unexpected("a piece that is not base64"))?;
        let bytes = self.bytes.saturating_add(data.len());
        if bytes > MAX_ATTACHMENT_BYTES {
            return Err(WireError::TooLong(bytes));
        }
        if self.open.len() >= MAX_OPEN && !self.open.contains_key(&message) {
            return Err(WireError::Unexpected("too many attachments at once"));
        }
        let parts = self.open.entry(message).or_default();
        if attachment == parts.len() && attachment < MAX_ATTACHMENTS {
            parts.push(data);
        } else if attachment + 1 == parts.len()
            && let Some(last) = parts.last_mut()
        {
            last.extend_from_slice(&data);
        } else {
            return Err(WireError::Unexpected("a piece out of order"));
        }
        self.bytes = bytes;
        Ok(())
    }

    /// The whole message, with the attachments whose pieces came before it.
    pub(crate) fn message(
        &mut self,
        body: Value,
        attachments: Option<Attachments>,
    ) -> Result<Message, WireError> {
        let Some(Attachments { message, count }) = attachments else {
            return Ok(Message {
                body,
                attachments: Vec::new(),
            });
        };
        let attachments = self.open.remove(&message).unwrap_or_default();
        self.bytes -= attachments.iter().map(Vec::len).sum::<usize>();
        if attachments.len() != count {
            return Err(WireError::Unexpected("a message without its attachments"));
        }
        Ok(Message { body, attachments })
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use serde_json::json;

    use super::{Inbox, MAX_OPEN};
    use crate::wire::{Attachments, MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS, WireError};

    #[test]
    fn pieces_of_two_messages_can_mix() -> Result<(), WireError> {
        let mut inbox = Inbox::default();
        let piece = |data: &[u8]| STANDARD.encode(data);
        inbox.piece(1, 0, &piece(b"ab"))?;
        inbox.piece(2, 0, &piece(b""))?;
        inbox.piece(1, 0, &piece(b"c"))?;
        inbox.piece(1, 1, &piece(b"d"))?;
        let first = Attachments {
            message: 1,
            count: 2,
        };
        let message = inbox.message(json!(1), Some(first))?;
        assert_eq!(message.attachments, [b"abc".to_vec(), b"d".to_vec()]);
        assert_eq!(inbox.bytes, 0);
        let second = Attachments {
            message: 2,
            count: 1,
        };
        let message = inbox.message(json!(2), Some(second))?;
        assert_eq!(message.attachments, [Vec::<u8>::new()]);
        assert!(inbox.message(json!(2), Some(second)).is_err());
        Ok(())
    }

    #[test]
    fn nothing_is_kept_beyond_the_limits() -> Result<(), WireError> {
        let mut inbox = Inbox::default();
        assert!(inbox.piece(1, 1, "").is_err(), "the first piece is missing");
        assert!(inbox.piece(1, 0, "?").is_err(), "not base64");

        let mut inbox = Inbox::default();
        let megabytes = STANDARD.encode(vec![0; 3 * 1024 * 1024]);
        let fitting = MAX_ATTACHMENT_BYTES / (3 * 1024 * 1024);
        for _ in 0..fitting {
            inbox.piece(1, 0, &megabytes)?;
        }
        let result = inbox.piece(2, 0, &megabytes);
        assert!(matches!(result, Err(WireError::TooLong(_))));

        let mut inbox = Inbox::default();
        for attachment in 0..MAX_ATTACHMENTS {
            inbox.piece(0, attachment, "")?;
        }
        assert!(inbox.piece(0, MAX_ATTACHMENTS, "").is_err());
        for (message, _) in (1..).zip(1..MAX_OPEN) {
            inbox.piece(message, 0, "")?;
        }
        assert!(inbox.piece(99, 0, "").is_err());
        Ok(())
    }
}
