//! Time-gated prompts waiting for a wall-clock send time.

use std::collections::VecDeque;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use super::message::{ContextAttachment, preserve_inline_attachments};

/// User prompt scheduled to send at a future wall-clock time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledPrompt {
    /// Monotonic local identifier within the session.
    pub id: u64,
    /// Trimmed user prompt text.
    pub text: String,
    /// Editor/file context attachments captured when scheduled.
    pub attachments: Vec<ContextAttachment>,
    /// Absolute time when this prompt should leave the scheduled list.
    pub send_at: SystemTime,
}

/// Scheduled prompts of one chat, ordered by enqueue time (not by `send_at`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScheduledPromptQueue {
    next_id: u64,
    items: VecDeque<ScheduledPrompt>,
}

impl ScheduledPromptQueue {
    /// Rebuilds the list from persisted prompts, keeping their order and IDs.
    ///
    /// New prompts get IDs above every restored ID so they never collide.
    #[must_use]
    pub fn from_prompts(prompts: Vec<ScheduledPrompt>) -> Self {
        let next_id = prompts.iter().map(|item| item.id).max().unwrap_or(0);
        Self {
            next_id,
            items: prompts.into(),
        }
    }

    /// Appends a scheduled prompt and returns its assigned local ID.
    pub fn enqueue(
        &mut self,
        text: String,
        attachments: Vec<ContextAttachment>,
        send_at: SystemTime,
    ) -> u64 {
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        self.items.push_back(ScheduledPrompt {
            id,
            text,
            attachments,
            send_at,
        });
        id
    }

    /// Removes every scheduled prompt whose `send_at` is at or before `now`, preserving relative
    /// order among the due items.
    pub fn take_due(&mut self, now: SystemTime) -> Vec<ScheduledPrompt> {
        let mut due = Vec::new();
        let mut kept = VecDeque::new();
        while let Some(item) = self.items.pop_front() {
            if item.send_at <= now {
                due.push(item);
            } else {
                kept.push_back(item);
            }
        }
        self.items = kept;
        due
    }

    /// Updates scheduled text and attachments in place while preserving `send_at` and position.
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

    /// Updates scheduled text in place, preserving attachments and `send_at`.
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

    /// Removes a specific scheduled prompt by ID.
    pub fn remove(&mut self, id: u64) -> Option<ScheduledPrompt> {
        let idx = self.items.iter().position(|item| item.id == id)?;
        self.items.remove(idx)
    }

    /// Removes all scheduled prompts.
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Returns `true` if there are no scheduled prompts.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Returns the number of scheduled prompts.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Earliest `send_at` among remaining items, if any.
    #[must_use]
    pub fn next_send_at(&self) -> Option<SystemTime> {
        self.items.iter().map(|item| item.send_at).min()
    }

    /// Iterates scheduled prompts in enqueue order.
    pub fn iter(&self) -> impl Iterator<Item = &ScheduledPrompt> {
        self.items.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn take_due_drains_only_elapsed_items_in_enqueue_order() {
        let mut queue = ScheduledPromptQueue::default();
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let early = queue.enqueue("Early".into(), Vec::new(), now - Duration::from_secs(10));
        let later = queue.enqueue("Later".into(), Vec::new(), now + Duration::from_secs(60));
        let also_due = queue.enqueue("Also due".into(), Vec::new(), now);

        let due = queue.take_due(now);
        assert_eq!(
            due.iter().map(|item| item.id).collect::<Vec<_>>(),
            vec![early, also_due]
        );
        assert_eq!(queue.len(), 1);
        assert_eq!(queue.iter().next().map(|item| item.id), Some(later));
        assert_eq!(queue.next_send_at(), Some(now + Duration::from_secs(60)));
    }

    #[test]
    fn edit_and_remove_preserve_send_at() {
        let mut queue = ScheduledPromptQueue::default();
        let send_at = SystemTime::UNIX_EPOCH + Duration::from_secs(5_000);
        let id = queue.enqueue("Draft".into(), Vec::new(), send_at);
        assert!(queue.edit_text(id, "  Updated  "));
        let item = queue.iter().next();
        assert_eq!(item.map(|p| p.text.as_str()), Some("Updated"));
        assert_eq!(item.map(|p| p.send_at), Some(send_at));
        assert!(queue.remove(id).is_some());
        assert!(queue.is_empty());
    }

    #[test]
    fn restored_list_keeps_send_times_and_never_reuses_ids() {
        let mut queue = ScheduledPromptQueue::default();
        let send_at = SystemTime::UNIX_EPOCH + Duration::from_secs(9_001);
        let first = queue.enqueue("First".into(), Vec::new(), send_at);
        let second = queue.enqueue("Second".into(), Vec::new(), send_at);
        queue.remove(first);

        let mut restored = ScheduledPromptQueue::from_prompts(queue.iter().cloned().collect());
        assert_eq!(restored, queue);
        assert!(restored.enqueue("Third".into(), Vec::new(), send_at) > second);
        assert_eq!(restored.next_send_at(), Some(send_at));
    }
}
