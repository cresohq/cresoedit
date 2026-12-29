//! The connection of another computer that runs `CresoEdit`: text messages both ways, which only
//! the two chat managers and editors understand.
//!
//! It uses the address, the pairing, and the tokens of the phones, but none of their messages.

use async_channel::{Receiver, Sender};

/// The route of the connection.
pub const COMPUTER_ROUTE: &str = "/api/computer/v1/ws";

/// The longest message a computer may send: a prompt with several images.
pub const MOST_COMPUTER_BYTES: usize = 64 * 1024 * 1024;

/// Text per part of a message. Short parts show on a slow line that the other side is still there.
const PART_BYTES: usize = 64 * 1024;
/// The longest part with its mark. It is longer than a part, because no character is cut.
pub const MOST_PART_BYTES: usize = PART_BYTES + 8;

/// Marks a part after which the same message goes on.
const GOES_ON: char = '+';
/// Marks the last part of a message.
const ENDS: char = '.';

/// A computer that connected, with the two ends of its connection. Dropping `outgoing` closes
/// the connection; `incoming` closes when the computer is gone.
#[derive(Debug, Clone)]
pub struct ComputerCaller {
    /// The paired device.
    pub device_id: String,
    /// What it says.
    pub incoming: Receiver<String>,
    /// What it hears.
    pub outgoing: Sender<String>,
}

impl PartialEq for ComputerCaller {
    fn eq(&self, other: &Self) -> bool {
        self.incoming.same_channel(&other.incoming)
    }
}

impl Eq for ComputerCaller {}

/// `text` in parts as they go over the connection.
#[must_use]
pub fn message_parts(text: &str) -> Vec<String> {
    let mut parts = Vec::with_capacity(text.len() / PART_BYTES + 1);
    let mut rest = text;
    loop {
        let (part, after) = rest.split_at(rest.ceil_char_boundary(PART_BYTES));
        let mark = if after.is_empty() { ENDS } else { GOES_ON };
        parts.push(format!("{mark}{part}"));
        if after.is_empty() {
            return parts;
        }
        rest = after;
    }
}

/// Why the parts are no message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PartError {
    /// The message is longer than allowed.
    #[error("the message is too long")]
    TooLong,
    /// The part has no mark this version knows.
    #[error("a part of a message is not understood")]
    Unknown,
}

/// Puts the parts of messages together again.
#[derive(Debug)]
pub struct MessageParts {
    text: String,
    most: usize,
}

impl MessageParts {
    /// For messages of at most `most` bytes.
    #[must_use]
    pub const fn new(most: usize) -> Self {
        Self {
            text: String::new(),
            most,
        }
    }

    /// Takes the next part and returns the message if it is complete now.
    ///
    /// # Errors
    /// The connection is of no use after an error.
    pub fn take(&mut self, part: &str) -> Result<Option<String>, PartError> {
        let (part, goes_on) = if let Some(part) = part.strip_prefix(GOES_ON) {
            (part, true)
        } else {
            (part.strip_prefix(ENDS).ok_or(PartError::Unknown)?, false)
        };
        if self.text.len().saturating_add(part.len()) > self.most {
            return Err(PartError::TooLong);
        }
        self.text.push_str(part);
        Ok((!goes_on).then(|| std::mem::take(&mut self.text)))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{MOST_PART_BYTES, MessageParts, PART_BYTES, PartError, message_parts};

    proptest! {
        #[test]
        fn a_message_arrives_as_it_was(start in 0..8_usize, letters in "[aé漢🙂]{0,40}") {
            // Around the place where a part ends, and with characters of every length there.
            let text = "x".repeat(PART_BYTES - start) + &letters.repeat(9);
            let mut parts = MessageParts::new(text.len());
            let sent = message_parts(&text);
            let (last, first) = sent.split_last().ok_or_else(|| TestCaseError::fail("no part"))?;
            for part in first {
                prop_assert!(part.len() <= MOST_PART_BYTES);
                prop_assert_eq!(parts.take(part), Ok(None));
            }
            prop_assert_eq!(parts.take(last), Ok(Some(text)));
        }
    }

    #[test]
    fn too_long_and_unknown_parts_are_refused() {
        let mut parts = MessageParts::new(4);
        assert_eq!(parts.take("+abc"), Ok(None));
        assert_eq!(parts.take(".de"), Err(PartError::TooLong));
        assert_eq!(MessageParts::new(4).take("abc"), Err(PartError::Unknown));
        assert_eq!(MessageParts::new(4).take("."), Ok(Some(String::new())));
    }
}
