//! Live updates of the one chat a client has open.
//!
//! Sending the whole chat on every change needs more upload than many home connections have, and
//! what does not fit queues up, so the phone falls further and further behind. A session instead
//! remembers what its client already has and sends only the difference. At most
//! [`MAX_UNCONFIRMED`] updates are on their way at a time: on a slow connection the next one waits
//! and then carries everything that happened meanwhile.

use std::sync::Arc;

use creso_agents::ChatMessage;
use serde_json::{Map, Value};
use tracing::warn;

use crate::protocol::{ChatDetailDto, ServerEvent};
use crate::state::RemoteBridge;

mod patch;
#[cfg(test)]
pub(crate) mod tests;

/// Updates sent before the client has to confirm one. More than one, so a long round trip alone
/// does not slow down the stream.
const MAX_UNCONFIRMED: u64 = 3;

/// A chat as a client has it.
#[derive(Debug, Clone)]
pub(crate) struct SentChat {
    /// Everything but the messages.
    head: Map<String, Value>,
    /// Shared with the chat itself, so unchanged messages compare by pointer.
    messages: Vec<Arc<ChatMessage>>,
}

impl SentChat {
    pub(crate) fn new(mut detail: ChatDetailDto) -> Result<Self, serde_json::Error> {
        let messages = std::mem::take(&mut detail.messages);
        let mut head = match serde_json::to_value(detail)? {
            Value::Object(head) => head,
            _ => Map::new(),
        };
        head.remove("messages");
        Ok(Self { head, messages })
    }

    /// The patch that creates this chat from nothing.
    fn full_patch(&self) -> Result<Value, serde_json::Error> {
        let mut chat = self.head.clone();
        chat.insert(
            String::from("messages"),
            serde_json::to_value(&self.messages)?,
        );
        Ok(patch::replace(Value::Object(chat)))
    }

    /// The patch from `previous` to this chat, or `None` when nothing changed.
    fn patch_from(&self, previous: &Self) -> Result<Option<Value>, serde_json::Error> {
        let (mut changed, removed) = patch::diff_keys(&previous.head, &self.head);
        if let Some(messages) = self.messages_patch(&previous.messages)? {
            changed.insert(String::from("messages"), messages);
        }
        if changed.is_empty() && removed.is_empty() {
            return Ok(None);
        }
        Ok(Some(patch::object_patch((changed, removed))))
    }

    fn messages_patch(
        &self,
        previous: &[Arc<ChatMessage>],
    ) -> Result<Option<Value>, serde_json::Error> {
        let mut entries = Vec::new();
        for (index, message) in self.messages.iter().enumerate() {
            let entry = match previous.get(index) {
                Some(old) if Arc::ptr_eq(old, message) => None,
                Some(old) => {
                    patch::diff(&serde_json::to_value(old)?, &serde_json::to_value(message)?)
                }
                None => Some(patch::replace(serde_json::to_value(message)?)),
            };
            entries.extend(entry.map(|entry| (index, entry)));
        }
        if entries.is_empty() && previous.len() == self.messages.len() {
            return Ok(None);
        }
        Ok(Some(patch::array_patch(self.messages.len(), &entries)))
    }
}

/// The chat one WebSocket session follows.
#[derive(Debug)]
pub(crate) struct LiveChat {
    /// Client-chosen number of this watch; tells late updates of an earlier one apart.
    watch: u64,
    workspace_id: String,
    chat_id: String,
    /// What the client has, `None` before the first full update.
    sent: Option<SentChat>,
    /// Whether the chat was compared with `sent` since the watch started.
    checked: bool,
    /// Number of the last update sent.
    seq: u64,
    /// Number of the last update the client confirmed.
    confirmed: u64,
}

impl LiveChat {
    /// Follows a chat from `sent`, the state the client loaded, or from nothing.
    pub(crate) const fn new(
        watch: u64,
        workspace_id: String,
        chat_id: String,
        sent: Option<SentChat>,
    ) -> Self {
        Self {
            watch,
            workspace_id,
            chat_id,
            sent,
            checked: false,
            seq: 0,
            confirmed: 0,
        }
    }

    /// Whether the client kept up well enough for another update.
    pub(crate) const fn can_send(&self) -> bool {
        self.seq.saturating_sub(self.confirmed) < MAX_UNCONFIRMED
    }

    /// Whether the client waits for the first look at the chat since it started to follow it.
    pub(crate) const fn is_new(&self) -> bool {
        !self.checked
    }

    /// The client applied update `seq` of `watch`.
    pub(crate) fn confirm(&mut self, watch: u64, seq: u64) {
        if watch == self.watch {
            self.confirmed = self.confirmed.max(seq.min(self.seq));
        }
    }

    /// The update that brings the client to the chat's current state, if anything changed.
    /// Archived and closed chats have no updates.
    pub(crate) fn next_update(&mut self, bridge: &RemoteBridge) -> Option<ServerEvent> {
        self.checked = true;
        let detail = bridge.active_chat_detail(&self.workspace_id, &self.chat_id)?;
        let result = SentChat::new(detail).and_then(|next| {
            let patch = match &self.sent {
                Some(sent) => next.patch_from(sent)?,
                None => Some(next.full_patch()?),
            };
            Ok((next, patch))
        });
        let (next, patch) = match result {
            Ok(update) => update,
            Err(error) => {
                warn!(%error, "Could not encode a live chat update");
                return None;
            }
        };
        self.sent = Some(next);
        let patch = patch?;
        self.seq += 1;
        Some(ServerEvent::ChatDelta {
            watch: self.watch,
            seq: self.seq,
            patch,
        })
    }
}
