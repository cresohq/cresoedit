//! What goes out to another computer, in parts.

use creso_remote::{MOST_COMPUTER_BYTES, message_parts};
use futures_util::SinkExt as _;
use futures_util::stream::SplitSink;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tracing::warn;

use super::{End, SILENCE_LIMIT, Socket, ended};
use crate::protocol::FromComputer;
use crate::words::ChatError;

/// The parts of the messages that go out, so that nothing else waits for a long one.
#[derive(Default)]
pub(super) struct Leaving(std::collections::VecDeque<String>);

impl Leaving {
    pub(super) fn add(&mut self, message: &FromComputer) -> Result<(), ChatError> {
        let text = serde_json::to_string(message).map_err(|error| {
            warn!(%error, "A message cannot be sent to another computer");
            ChatError::Message(error.to_string())
        })?;
        if text.len() > MOST_COMPUTER_BYTES {
            return Err(ChatError::TooLarge);
        }
        self.0.extend(message_parts(&text));
        Ok(())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn next(&mut self) -> Option<String> {
        self.0.pop_front()
    }
}

pub(super) type Outgoing = SplitSink<Socket, Message>;

/// Sends `part` and gives the connection back.
pub(super) async fn send_part(mut tx: Outgoing, part: Option<String>) -> Result<Outgoing, End> {
    let Some(part) = part else {
        return Ok(tx);
    };
    match timeout(SILENCE_LIMIT, tx.send(Message::text(part))).await {
        Ok(Ok(())) => Ok(tx),
        Ok(Err(error)) => Err(ended(&error)),
        Err(_) => Err(End::Lost("no answer".to_owned())),
    }
}

/// Says goodbye, so that the other computer keeps nothing for this one.
pub(super) async fn leave(mut tx: Outgoing, leaving: &mut Leaving) -> Result<(), End> {
    // Without it, the other computer notices the end a little later.
    let _ = leaving.add(&FromComputer::Leaves);
    let goodbye = async {
        for part in leaving.0.drain(..) {
            tx.send(Message::text(part)).await?;
        }
        tx.close().await
    };
    goodbye.await.map_err(|error| ended(&error))
}
