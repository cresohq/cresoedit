use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{AgentPlan, ToolCallInfo};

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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PromptQueue {
    next_id: u64,
    items: std::collections::VecDeque<QueuedPrompt>,
}

impl PromptQueue {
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

    /// Removes and returns the oldest queued prompt in FIFO order.
    pub fn pop_next(&mut self) -> Option<QueuedPrompt> {
        self.items.pop_front()
    }

    /// Updates queued text in place, preserving its attachments and position.
    /// Returns false if the prompt does not exist or would be empty.
    pub fn edit_text(&mut self, id: u64, text: &str) -> bool {
        let Some(item) = self.items.iter_mut().find(|item| item.id == id) else {
            return false;
        };
        let text = text.trim();
        if text.is_empty() && item.attachments.is_empty() {
            return false;
        }
        if item.text != text {
            preserve_inline_attachments(&item.text, text, &mut item.attachments);
        }
        text.clone_into(&mut item.text);
        true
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_other_prompts_preserves_the_selected_prompt_and_its_id() {
        let mut queue = PromptQueue::default();
        let first = queue.enqueue("First".into(), Vec::new());
        let second = queue.enqueue("Second".into(), Vec::new());
        queue.enqueue("Third".into(), Vec::new());

        queue.clear_except(second);
        assert_eq!(queue.len(), 1);
        assert_eq!(queue.iter().next().map(|item| item.id), Some(second));

        queue.clear_except(first);
        assert!(queue.is_empty());
    }

    #[test]
    fn prompt_queue_preserves_fifo_order_and_supports_targeted_removal() {
        let mut queue = PromptQueue::default();
        assert!(queue.is_empty());

        let id1 = queue.enqueue(String::from("First"), Vec::new());
        let id2 = queue.enqueue(String::from("Second"), Vec::new());
        let id3 = queue.enqueue(String::from("Third"), Vec::new());
        assert_eq!(queue.len(), 3);

        let removed = queue.remove(id2);
        assert_eq!(removed.map(|item| item.text), Some(String::from("Second")));
        assert_eq!(queue.len(), 2);

        let first = queue.pop_next();
        assert_eq!(first.as_ref().map(|item| item.id), Some(id1));
        assert_eq!(first.map(|item| item.text), Some(String::from("First")));

        let third = queue.pop_next();
        assert_eq!(third.as_ref().map(|item| item.id), Some(id3));
        assert!(queue.is_empty());
        assert!(queue.pop_next().is_none());
    }

    #[test]
    fn editing_queued_text_preserves_order_and_attachments() {
        let attachment = ContextAttachment {
            label: String::from("main.rs"),
            path: PathBuf::from("src/main.rs"),
            line_range: None,
            snippet: None,
            image: None,
            prompt_skill: false,
            inline_range: None,
        };
        let mut queue = PromptQueue::default();
        let first = queue.enqueue(String::from("First"), Vec::new());
        let second = queue.enqueue(String::from("Second"), vec![attachment.clone()]);

        assert!(!queue.edit_text(first, "  "));
        assert!(queue.edit_text(second, "  Updated\nmessage  "));
        let edited_text = queue
            .iter()
            .find(|item| item.id == second)
            .map(|item| item.text.as_str());
        assert_eq!(edited_text, Some("Updated\nmessage"));
        assert!(queue.edit_text(second, ""));
        assert_eq!(queue.pop_next().map(|item| item.id), Some(first));
        assert_eq!(
            queue.pop_next(),
            Some(QueuedPrompt {
                id: second,
                text: String::new(),
                attachments: vec![attachment],
            })
        );
    }

    #[test]
    fn editing_queued_prompt_updates_inline_attachments_and_deserializes_legacy_json()
    -> Result<(), serde_json::Error> {
        let legacy: ContextAttachment = serde_json::from_str(
            r#"{"label":"main.rs","path":"src/main.rs","line_range":null,"snippet":null}"#,
        )?;
        assert_eq!(legacy.inline_range, None);

        let mut queue = PromptQueue::default();
        let id = queue.enqueue(String::from("Before @paste"), vec![legacy.clone()]);
        assert!(!queue.edit(id, "   ", Vec::new()));

        let mut updated = legacy;
        updated.inline_range = Some((6, 12));
        assert!(queue.edit(id, "  See @paste  ", vec![updated.clone()]));
        assert_eq!(
            queue.pop_next(),
            Some(QueuedPrompt {
                id,
                text: String::from("See @paste"),
                attachments: vec![updated],
            })
        );
        Ok(())
    }

    #[test]
    fn editing_plain_text_rebases_inline_tokens_and_keeps_replaced_ones_attached()
    -> Result<(), serde_json::Error> {
        let attachment: ContextAttachment = serde_json::from_str(
            r#"{"label":"main.rs","path":"src/main.rs","line_range":null,"snippet":null,"inline_range":[3,11]}"#,
        )?;
        let mut queue = PromptQueue::default();
        let id = queue.enqueue(String::from("Go @main.rs now"), vec![attachment.clone()]);

        assert!(queue.edit_text(id, "Ändere @main.rs now"));
        let shifted = queue.iter().next().and_then(|item| {
            let (start, end) = item.attachments.first()?.inline_range?;
            item.text.get(start..end)
        });
        assert_eq!(shifted, Some("@main.rs"));

        assert!(queue.edit_text(id, "Ändere die Datei now"));
        assert_eq!(
            queue.pop_next(),
            Some(QueuedPrompt {
                id,
                text: String::from("Ändere die Datei now"),
                attachments: vec![ContextAttachment {
                    inline_range: None,
                    ..attachment
                }],
            })
        );
        Ok(())
    }
}
