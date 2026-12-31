//! Serialized prompt queue.
use crate::{QueuedPrompt, ScheduledPrompt};
use serde::{Deserialize, Serialize};
/// Persisted send queue and planned messages of a chat, so they survive an app restart.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredPromptQueue {
    /// Queued prompts in dispatch order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prompts: Vec<QueuedPrompt>,
    /// Prompts planned for a later wall-clock time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scheduled: Vec<ScheduledPrompt>,
    /// When true, the queue was still draining at save time and resumes automatically on reopen.
    /// A paused queue (e.g. after the user stopped a turn) stays paused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resume: bool,
}

impl StoredPromptQueue {
    /// Returns `true` when no prompts are queued or planned.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.prompts.is_empty() && self.scheduled.is_empty()
    }
}
