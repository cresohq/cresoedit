//! What still has to be sent to one side of a connection, within limits.
//!
//! Sending never waits: a message that does not fit is refused, and the sender learns when there
//! is room again. So a program that stopped reading costs a bounded amount of memory and nobody's
//! time.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use thiserror::Error;
use tokio::sync::Notify;

use crate::wire::{
    Attachments, Bye, Frame, MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS, PIECE_BYTES, WireError, encode,
};

/// Messages waiting for one side, without attachments. Room for at least two of the longest.
const MAX_WAITING_BYTES: usize = 8 * 1024 * 1024;

/// Why a message was not sent. Nothing of it is kept.
#[derive(Debug, Error)]
pub enum SendError {
    /// The connection has ended.
    #[error("the connection has ended")]
    Closed,
    /// The other side does not keep up. A `Room` event follows once everything was sent.
    #[error("the other side does not keep up")]
    Full,
    /// The message can never be sent.
    #[error(transparent)]
    Invalid(#[from] WireError),
}

/// Sends messages to the other side; clones share the connection.
#[derive(Debug, Clone)]
pub struct Sender(pub(crate) Arc<Outbox>);

impl Sender {
    /// Sends `body` without waiting.
    ///
    /// # Errors
    /// When the connection ended, the other side does not keep up, or the message is too long.
    pub fn send(&self, body: Value) -> Result<(), SendError> {
        self.0.push(body, Vec::new())
    }

    /// Sends `body` with attachments, without waiting. They travel in pieces: messages sent
    /// later without attachments may arrive first.
    ///
    /// # Errors
    /// As [`Self::send`], and when there are too many or too large attachments.
    pub fn send_with(&self, body: Value, attachments: Vec<Arc<[u8]>>) -> Result<(), SendError> {
        self.0.push(body, attachments)
    }

    /// Ends the connection. What was sent before gets a short time to arrive.
    pub fn disconnect(&self) {
        self.0.end(None);
    }
}

/// What the writing side of the connection does next.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    Write(Vec<u8>),
    /// Everything was sent after a message had been refused.
    Room,
    /// Nothing follows.
    End,
}

#[derive(Debug, Default)]
pub(crate) struct Outbox {
    state: Mutex<State>,
    message_ids: AtomicU64,
    changed: Notify,
    ended: Notify,
}

#[derive(Debug, Default)]
struct State {
    /// Replaces the one before it that was not sent yet.
    report: Option<Vec<u8>>,
    messages: VecDeque<Vec<u8>>,
    message_bytes: usize,
    large: VecDeque<Large>,
    large_bytes: usize,
    /// Pieces and messages take turns.
    piece_was_last: bool,
    refused: bool,
    end: End,
}

/// Whether the connection ends once everything was sent.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum End {
    #[default]
    Open,
    /// Ends with this as the last message.
    Saying(Bye),
    Silent,
}

/// A message with attachments, sent up to `offset` in the attachment number `current`.
#[derive(Debug)]
struct Large {
    id: u64,
    attachments: Vec<Arc<[u8]>>,
    message: Vec<u8>,
    current: usize,
    offset: usize,
}

impl Outbox {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push(&self, body: Value, attachments: Vec<Arc<[u8]>>) -> Result<(), SendError> {
        let bytes = attachments.iter().map(|data| data.len()).sum();
        if bytes > MAX_ATTACHMENT_BYTES {
            return Err(WireError::TooLong(bytes).into());
        }
        if attachments.len() > MAX_ATTACHMENTS {
            return Err(WireError::Unexpected("too many attachments").into());
        }
        let id = self.message_ids.fetch_add(1, Ordering::Relaxed);
        let message = encode(&Frame::Message {
            body,
            attachments: (!attachments.is_empty()).then_some(Attachments {
                message: id,
                count: attachments.len(),
            }),
        })?;
        {
            let mut state = self.state();
            if state.end != End::Open {
                return Err(SendError::Closed);
            }
            let message_bytes = state.message_bytes + message.len();
            let large_bytes = state.large_bytes + bytes;
            if message_bytes > MAX_WAITING_BYTES || large_bytes > MAX_ATTACHMENT_BYTES {
                state.refused = true;
                return Err(SendError::Full);
            }
            state.message_bytes = message_bytes;
            state.large_bytes = large_bytes;
            if attachments.is_empty() {
                state.messages.push_back(message);
            } else {
                state.large.push_back(Large {
                    id,
                    attachments,
                    message,
                    current: 0,
                    offset: 0,
                });
            }
        }
        self.changed.notify_one();
        Ok(())
    }

    /// Sends the newest report about the work of the manager, before everything else.
    pub(crate) fn report(&self, report: Vec<u8>) {
        self.state().report = Some(report);
        self.changed.notify_one();
    }

    /// Ends the connection, after everything that waits and `bye`. The first call counts.
    pub(crate) fn end(&self, bye: Option<Bye>) {
        {
            let mut state = self.state();
            if state.end == End::Open {
                state.end = bye.map_or(End::Silent, End::Saying);
            }
        }
        self.changed.notify_one();
        self.ended.notify_one();
    }

    /// Returns once [`Self::end`] was called. For one waiting task.
    pub(crate) async fn ended(&self) {
        self.ended.notified().await;
    }

    /// Waits for the next thing to do. For one waiting task.
    pub(crate) async fn next(&self) -> Next {
        loop {
            let next = self.state().next();
            if let Some(next) = next {
                return next;
            }
            self.changed.notified().await;
        }
    }
}

impl State {
    fn next(&mut self) -> Option<Next> {
        if let Some(report) = self.report.take() {
            return Some(Next::Write(report));
        }
        if (!self.piece_was_last || self.messages.is_empty())
            && let Some(piece) = self.next_piece()
        {
            self.piece_was_last = true;
            return Some(Next::Write(piece));
        }
        self.piece_was_last = false;
        if let Some(message) = self.messages.pop_front() {
            self.message_bytes -= message.len();
            return Some(Next::Write(message));
        }
        if std::mem::take(&mut self.refused) {
            return Some(Next::Room);
        }
        match self.end {
            End::Open => None,
            End::Saying(reason) => {
                self.end = End::Silent;
                encode(&Frame::Bye { reason }).ok().map(Next::Write)
            }
            End::Silent => Some(Next::End),
        }
    }

    /// The next piece of the first large message, or the message itself after its last piece.
    fn next_piece(&mut self) -> Option<Vec<u8>> {
        let large = self.large.front_mut()?;
        if let Some(attachment) = large.attachments.get(large.current) {
            let rest = attachment.get(large.offset..).unwrap_or_default();
            let piece = rest.get(..PIECE_BYTES).unwrap_or(rest);
            let frame = Frame::Piece {
                message: large.id,
                attachment: large.current,
                data: STANDARD.encode(piece),
            };
            if piece.len() == rest.len() {
                large.current += 1;
                large.offset = 0;
            } else {
                large.offset += piece.len();
            }
            // A piece is far below the limit and always valid JSON.
            return encode(&frame).ok();
        }
        let large = self.large.pop_front()?;
        self.message_bytes -= large.message.len();
        self.large_bytes -= large
            .attachments
            .iter()
            .map(|data| data.len())
            .sum::<usize>();
        Some(large.message)
    }
}

#[cfg(test)]
mod tests;
