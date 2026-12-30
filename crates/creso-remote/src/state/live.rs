//! What open chats need to update live: the change signal and the states clients loaded.

use std::collections::VecDeque;

use tokio::sync::watch;

use super::RemoteBridge;
use crate::live::SentChat;

/// Loaded chat states kept until their client starts to follow the chat. A client whose state was
/// dropped gets the whole chat once instead.
const MAX_LIVE_BASES: usize = 8;

/// One chat state as a client loaded it.
#[derive(Debug)]
struct LiveBase {
    id: String,
    workspace_id: String,
    chat_id: String,
    chat: SentChat,
}

/// Chat states handed out by the chat route, oldest first.
#[derive(Debug, Default)]
pub(super) struct LiveBases(VecDeque<LiveBase>);

impl RemoteBridge {
    /// Signals every sync of the chats; a session reads the current state when it can send.
    pub(crate) fn subscribe_chat_changes(&self) -> watch::Receiver<u64> {
        self.inner.chat_changes.subscribe()
    }

    /// Grows with every sync that changed the chats.
    #[must_use]
    pub fn chat_revision(&self) -> u64 {
        *self.inner.chat_changes.borrow()
    }

    pub(super) fn signal_chat_changes(&self) {
        self.inner
            .chat_changes
            .send_modify(|revision| *revision = revision.wrapping_add(1));
    }

    /// Remembers the chat state a client is about to load and returns its ID. The ID is random,
    /// so it never fits a state of another CresoEdit process that takes over the server.
    pub(crate) fn remember_live_base(
        &self,
        workspace_id: &str,
        chat_id: &str,
        chat: SentChat,
    ) -> Option<String> {
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes).ok()?;
        let id = hex::encode(bytes);
        let mut bases = self.inner.live_bases.lock().ok()?;
        if bases.0.len() >= MAX_LIVE_BASES {
            bases.0.pop_front();
        }
        bases.0.push_back(LiveBase {
            id: id.clone(),
            workspace_id: workspace_id.to_owned(),
            chat_id: chat_id.to_owned(),
            chat,
        });
        Some(id)
    }

    /// Takes the remembered state `id` of a chat, if it is still there.
    pub(crate) fn take_live_base(
        &self,
        workspace_id: &str,
        chat_id: &str,
        id: &str,
    ) -> Option<SentChat> {
        let mut bases = self.inner.live_bases.lock().ok()?;
        let index = bases.0.iter().position(|base| {
            base.id == id && base.workspace_id == workspace_id && base.chat_id == chat_id
        })?;
        bases.0.remove(index).map(|base| base.chat)
    }

    pub(super) fn clear_live_bases(&self) {
        if let Ok(mut bases) = self.inner.live_bases.lock() {
            bases.0.clear();
        }
    }
}
