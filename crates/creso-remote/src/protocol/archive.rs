use creso_agents::ArchivedChat;

use super::ChatSummaryDto;

/// Archive list metadata and a handle for reading the detail on demand.
#[derive(Debug, Clone)]
pub struct ArchivedChatSnapshot {
    /// Summary sent to companion clients.
    pub summary: ChatSummaryDto,
    /// Transcript locator used by the detail endpoint.
    pub transcript: ArchivedChat,
}

/// Completion of a restore requested by an HTTP client.
#[derive(Debug, Clone)]
pub struct ArchiveRestoreReply(async_channel::Sender<Result<(), String>>);

impl ArchiveRestoreReply {
    pub(crate) fn new() -> (Self, async_channel::Receiver<Result<(), String>>) {
        let (sender, receiver) = async_channel::bounded(1);
        (Self(sender), receiver)
    }

    /// Returns the restore outcome to the requesting client.
    pub fn respond(self, result: Result<(), String>) {
        let _ = self.0.try_send(result);
    }
}

impl PartialEq for ArchiveRestoreReply {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}

impl Eq for ArchiveRestoreReply {}
