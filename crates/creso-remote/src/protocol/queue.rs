//! Queued and scheduled prompt DTOs for the Remote Companion chat detail payload.

use std::time::{SystemTime, UNIX_EPOCH};

use creso_agents::{PromptQueue, ScheduledPromptQueue};
use serde::{Deserialize, Serialize};

/// Request payload for sending a prompt via REST or WebSocket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendPromptRequest {
    /// Prompt text.
    pub prompt: String,
}

/// A waiting prompt with its stable queue identifier and send state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedPromptDto {
    /// Queue identifier scoped to the chat.
    pub id: u64,
    /// Message text, possibly empty for an attachment-only prompt.
    pub text: String,
    /// Number of attachments stored with the message on the host.
    pub attachment_count: usize,
    /// Whether this message has been selected to send when the active turn stops.
    pub sending: bool,
}

impl QueuedPromptDto {
    /// Returns waiting prompts in FIFO order without copying attachment contents.
    #[must_use]
    pub fn from_queue(queue: &PromptQueue, send_now: Option<u64>) -> Vec<Self> {
        queue
            .iter()
            .map(|prompt| Self {
                id: prompt.id,
                text: prompt.text.clone(),
                attachment_count: prompt.attachments.len(),
                sending: send_now == Some(prompt.id),
            })
            .collect()
    }
}

/// A planned prompt waiting for a wall-clock send time on the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledPromptDto {
    /// Identifier scoped to the chat's scheduled list.
    pub id: u64,
    /// Message text, possibly empty for an attachment-only prompt.
    pub text: String,
    /// Number of attachments stored with the message on the host.
    pub attachment_count: usize,
    /// Absolute UNIX timestamp (seconds) when the host should send this prompt.
    pub send_at_secs: u64,
}

impl ScheduledPromptDto {
    /// Returns planned prompts in enqueue order without copying attachment contents.
    #[must_use]
    pub fn from_queue(queue: &ScheduledPromptQueue) -> Vec<Self> {
        queue
            .iter()
            .map(|prompt| Self {
                id: prompt.id,
                text: prompt.text.clone(),
                attachment_count: prompt.attachments.len(),
                send_at_secs: system_time_unix_secs(prompt.send_at),
            })
            .collect()
    }
}

/// Replaces the text of one queued prompt, preserving its queue position and attachments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditQueuedPromptRequest {
    /// Text shown when the companion opened the editor, used to detect intervening edits.
    pub original_text: String,
    /// Replacement text.
    pub text: String,
}

/// Reasons a queued edit or removal can be rejected by the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueuedPromptEditError {
    /// The chat or its queued message is gone.
    Missing,
    /// Someone edited the message while the companion editor was open.
    Changed,
    /// The message is already being sent.
    Sending,
    /// The new text and the existing attachments are both empty.
    Empty,
}

/// A pending HTTP response for a queued edit or removal, carried with the desktop command.
#[derive(Debug, Clone)]
pub struct QueuedPromptEditReply(async_channel::Sender<Result<(), QueuedPromptEditError>>);

impl QueuedPromptEditReply {
    pub(crate) fn new() -> (
        Self,
        async_channel::Receiver<Result<(), QueuedPromptEditError>>,
    ) {
        let (sender, receiver) = async_channel::bounded(1);
        (Self(sender), receiver)
    }

    /// Applies the change and returns its result to the waiting client, if still connected.
    pub fn respond_with(self, apply: impl FnOnce() -> Result<(), QueuedPromptEditError>) {
        if !self.0.is_closed() {
            let _ = self.0.try_send(apply());
        }
    }
}

impl PartialEq for QueuedPromptEditReply {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}

impl Eq for QueuedPromptEditReply {}

fn system_time_unix_secs(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn scheduled_dto_maps_send_at_to_unix_secs() {
        let mut queue = ScheduledPromptQueue::default();
        let send_at = UNIX_EPOCH + Duration::from_secs(90);
        let id = queue.enqueue(String::from("Later"), Vec::new(), send_at);
        let items = ScheduledPromptDto::from_queue(&queue);
        assert_eq!(
            items,
            vec![ScheduledPromptDto {
                id,
                text: String::from("Later"),
                attachment_count: 0,
                send_at_secs: 90,
            }]
        );
    }
}
