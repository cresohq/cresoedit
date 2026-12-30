use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{AgentPlan, ProviderId, ToolCallInfo};

/// User prompt queued while an agent session is busy and automatically dispatched next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedPrompt {
    /// Monotonic local queue identifier within the session.
    pub id: u64,
    /// Trimmed user prompt text.
    pub text: String,
    /// Editor/file context attachments captured when queued.
    pub attachments: Vec<ContextAttachment>,
}

/// FIFO queue of pending user prompts waiting for an agent session to become idle.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PromptQueue {
    next_id: u64,
    items: std::collections::VecDeque<QueuedPrompt>,
}

impl PromptQueue {
    /// Rebuilds a queue from persisted prompts, keeping their order and IDs.
    ///
    /// New prompts get IDs above every restored ID so they never collide.
    #[must_use]
    pub fn from_prompts(prompts: Vec<QueuedPrompt>) -> Self {
        let next_id = prompts.iter().map(|item| item.id).max().unwrap_or(0);
        Self {
            next_id,
            items: prompts.into(),
        }
    }

    /// Appends a prompt to the back of the queue and returns its assigned local ID.
    pub fn enqueue(&mut self, text: String, attachments: Vec<ContextAttachment>) -> u64 {
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        self.items.push_back(QueuedPrompt {
            id,
            text,
            attachments,
        });
        id
    }

    /// Inserts a prompt at the front of the queue and returns its assigned local ID.
    pub fn enqueue_front(&mut self, text: String, attachments: Vec<ContextAttachment>) -> u64 {
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        self.items.push_front(QueuedPrompt {
            id,
            text,
            attachments,
        });
        id
    }

    /// Removes and returns the oldest queued prompt in FIFO order.
    pub fn pop_next(&mut self) -> Option<QueuedPrompt> {
        self.items.pop_front()
    }

    /// Updates queued text in place, preserving its attachments and position.
    /// Returns false if the prompt does not exist or would be empty.
    pub fn edit_text(&mut self, id: u64, text: &str) -> bool {
        self.items
            .iter_mut()
            .find(|item| item.id == id)
            .is_some_and(|item| edit_prompt_text(&mut item.text, &mut item.attachments, text))
    }

    /// Updates queued text and attachments in place while preserving queue position.
    /// Returns false if the prompt does not exist or would be empty.
    pub fn edit(&mut self, id: u64, text: &str, attachments: Vec<ContextAttachment>) -> bool {
        let Some(item) = self.items.iter_mut().find(|item| item.id == id) else {
            return false;
        };
        let text = text.trim();
        if text.is_empty() && attachments.is_empty() {
            return false;
        }
        text.clone_into(&mut item.text);
        item.attachments = attachments;
        true
    }

    /// Removes a specific queued prompt by ID and returns it if present.
    pub fn remove(&mut self, id: u64) -> Option<QueuedPrompt> {
        let idx = self.items.iter().position(|item| item.id == id)?;
        self.items.remove(idx)
    }

    /// Puts a prompt taken out of the queue back at its head, keeping its ID.
    pub fn requeue_front(&mut self, prompt: QueuedPrompt) {
        self.next_id = self.next_id.max(prompt.id);
        self.items.push_front(prompt);
    }

    /// Puts a prompt taken out of the queue back at `place`, keeping its ID.
    pub fn put_back(&mut self, prompt: QueuedPrompt, place: usize) {
        self.next_id = self.next_id.max(prompt.id);
        self.items.insert(place.min(self.items.len()), prompt);
    }

    /// Removes all queued prompts.
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Removes every queued prompt except the one with the given ID.
    pub fn clear_except(&mut self, id: u64) {
        self.items.retain(|item| item.id == id);
    }

    /// Returns `true` if there are no queued prompts.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Returns the number of queued prompts.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Iterates over queued prompts in FIFO dispatch order.
    pub fn iter(&self) -> impl Iterator<Item = &QueuedPrompt> {
        self.items.iter()
    }
}

/// Replaces the text of a waiting prompt and keeps its attachments. Returns `false` and changes
/// nothing when the prompt would be empty.
pub(super) fn edit_prompt_text(
    current: &mut String,
    attachments: &mut [ContextAttachment],
    text: &str,
) -> bool {
    let text = text.trim();
    if text.is_empty() && attachments.is_empty() {
        return false;
    }
    if current != text {
        preserve_inline_attachments(current, text, attachments);
    }
    text.clone_into(current);
    true
}

pub(super) fn preserve_inline_attachments(
    old: &str,
    new: &str,
    attachments: &mut [ContextAttachment],
) {
    if attachments.iter().all(|item| item.inline_range.is_none()) {
        return;
    }
    let prefix_len: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(old, new)| old == new)
        .map(|(ch, _)| ch.len_utf8())
        .sum();
    let suffix_len: usize = old
        .get(prefix_len..)
        .unwrap_or_default()
        .chars()
        .rev()
        .zip(new.get(prefix_len..).unwrap_or_default().chars().rev())
        .take_while(|(old, new)| old == new)
        .map(|(ch, _)| ch.len_utf8())
        .sum();
    let old_suffix = old.len() - suffix_len;
    let new_suffix = new.len() - suffix_len;

    for attachment in attachments {
        attachment.inline_range = attachment.inline_range.and_then(|(start, end)| {
            if start >= end || old.get(start..end).is_none() {
                None
            } else if end <= prefix_len {
                Some((start, end))
            } else if start >= old_suffix {
                Some((
                    new_suffix + (start - old_suffix),
                    new_suffix + (end - old_suffix),
                ))
            } else {
                // An edited inline token becomes a header attachment so it cannot replace prose.
                None
            }
        });
    }
}

/// Code or file snippet attached to a user prompt from the editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextAttachment {
    /// Short chip label (e.g. `"workspace.rs:120-145"`).
    pub label: String,
    /// Absolute or workspace-relative file path, empty for clipboard images.
    pub path: PathBuf,
    /// Optional 1-based inclusive line range.
    pub line_range: Option<(usize, usize)>,
    /// Optional selected text snippet.
    pub snippet: Option<String>,
    /// Inline clipboard image, when the attachment represents an image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<crate::AttachedImage>,
    /// Expand a saved prompt directly into the message at its chip position.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prompt_skill: bool,
    /// Optional UTF-8 byte range (`start..end`) inside the user prompt text where this
    /// attachment sits inline. `None` represents a header attachment (e.g. screenshots or
    /// legacy stored messages).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_range: Option<(usize, usize)>,
}

/// Role of a single entry in an agent chat timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChatMessageRole {
    /// Prompt authored by the user.
    User,
    /// Response generated by the CLI agent.
    Assistant,
    /// Informational or error notice emitted by CresoEdit.
    System,
}

/// Single chat turn rendered inside the agent timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// Monotonic local message identifier within the session.
    pub id: u64,
    /// Message author role.
    pub role: ChatMessageRole,
    /// Main markdown/text body.
    pub text: String,
    /// Collapsible reasoning/thinking stream accumulated during the turn.
    pub thinking: String,
    /// Tool calls invoked during this assistant turn.
    pub tool_calls: Vec<ToolCallInfo>,
    /// Attached editor context chips for user prompts.
    pub context_chips: Vec<ContextAttachment>,
    /// Codex turn boundary and attributable edits recorded for this user prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<crate::CodexCheckpoint>,
    /// Optional structured plan attached to this assistant turn (Cursor Plan Mode).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<AgentPlan>,
    /// Whether this message is still actively receiving streaming chunks.
    pub is_streaming: bool,
    /// Unix time (seconds) when the message was added; `None` for chats saved before
    /// messages carried a time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at_secs: Option<u64>,
    /// Provider that wrote this assistant reply; `None` for other roles and for chats saved
    /// before replies remembered their provider (they show the chat's current provider).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_provider"
    )]
    pub provider: Option<ProviderId>,
    /// Where the answer of a finished turn starts in `text` (bytes): after the last tool, so
    /// without the notes the agent wrote in between. `None` while the turn runs, when it was
    /// stopped or failed, for every other message, and for chats saved before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_start: Option<usize>,
}

/// Reads a stored provider id, dropping ids from newer builds instead of failing the chat.
fn lenient_provider<'de, D>(deserializer: D) -> Result<Option<ProviderId>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let key = Option::<String>::deserialize(deserializer)?;
    Ok(key.as_deref().and_then(ProviderId::from_stored_key))
}

impl ChatMessage {
    /// Stable marker for an automatic prompt in the stored system timeline.
    pub const DELEGATION_WAKE: &str = "CresoEdit · Background tasks: ";

    /// System notifications that start an actual provider turn own their checkpoints too.
    #[must_use]
    pub fn is_turn_prompt(&self) -> bool {
        self.role == ChatMessageRole::User
            || (self.role == ChatMessageRole::System
                && self.text.starts_with(Self::DELEGATION_WAKE))
    }

    /// Provider shown as this assistant reply's author: the one that wrote it, or
    /// `chat_provider` for replies saved before messages remembered their provider.
    #[must_use]
    pub fn author_provider(&self, chat_provider: ProviderId) -> ProviderId {
        self.provider.unwrap_or(chat_provider)
    }

    /// The answer the turn ended with, without the notes before it. The whole text when it is not
    /// known where the answer starts.
    #[must_use]
    pub fn answer(&self) -> &str {
        self.answer_start
            .and_then(|start| self.text.get(start..))
            .unwrap_or(&self.text)
    }
}

/// The last reply with text since the last user message.
#[must_use]
pub fn last_non_empty_assistant_text(messages: &[Arc<ChatMessage>]) -> Option<&str> {
    messages
        .iter()
        .rev()
        .take_while(|msg| msg.role != ChatMessageRole::User)
        .find(|msg| msg.role == ChatMessageRole::Assistant && !msg.text.trim().is_empty())
        .map(|msg| msg.text.as_str())
}

#[cfg(test)]
mod tests;
