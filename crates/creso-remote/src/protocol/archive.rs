use crate::reply::Reply;
use creso_agents::ArchivedChat;
use serde::{Deserialize, Serialize};

use super::ChatSummaryDto;

/// Archive list metadata and a handle for reading the detail on demand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivedChatSnapshot {
    /// Summary sent to companion clients.
    pub summary: ChatSummaryDto,
    /// Transcript locator used by the detail endpoint.
    pub transcript: ArchivedChat,
}

/// Completion of a restore requested by an HTTP client.
pub type ArchiveRestoreReply = Reply<Result<(), String>>;
