//! Queuing prompts in a chat and removing waiting ones.

use creso_agents::{AgentRunState, ContextAttachment, QueuedPrompt};

use super::AgentSessionState;

impl AgentSessionState {
    /// Prompt set to dispatch when the background CLI connection is ready.
    pub fn connecting_prompt(&self) -> Option<&QueuedPrompt> {
        if self.run_state != AgentRunState::Connecting || !self.hub_connected {
            return None;
        }
        self.next_queued_prompt()
    }

    /// Queues a prompt typed while the agent is busy, consuming any attachments sent with it.
    /// Returns `true` when this is the first prompt waiting for the connection.
    pub fn queue_user_prompt(
        &mut self,
        prompt: String,
        attachments: Vec<ContextAttachment>,
        run_state: AgentRunState,
    ) -> bool {
        let first_while_connecting =
            run_state == AgentRunState::Connecting && self.prompt_queue.is_empty();
        if !attachments.is_empty() {
            self.attachments.clear();
        }
        self.clear_prompt_suggestion();
        self.prompt_queue.enqueue(prompt, attachments);
        tracing::info!(
            chat_id = %self.chat_id,
            queued = self.prompt_queue.len(),
            "Queued agent prompt"
        );
        first_while_connecting
    }

    /// Whether this chat has anything worth writing to the chat store.
    pub fn has_persistable_content(&self) -> bool {
        !self.messages.is_empty()
            || !self.prompt_queue.is_empty()
            || !self.scheduled_prompts.is_empty()
    }

    pub fn next_queued_prompt(&self) -> Option<&QueuedPrompt> {
        self.prompt_queue
            .iter()
            .find(|item| self.send_now.is_none_or(|id| id == item.id))
    }

    /// Removes queued prompt `id` and clears a pending "Send now" that pointed to it, so the
    /// queue does not wait for a message that is gone. Returns whether the prompt was queued.
    pub fn remove_queued_prompt(&mut self, id: u64) -> bool {
        if self.send_now == Some(id) {
            self.send_now = None;
        }
        let removed = self.prompt_queue.remove(id).is_some();
        if removed {
            self.mark_unasked(id, false);
        }
        removed
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use creso_agents::ProviderId;

    use super::*;

    fn new_chat() -> AgentSessionState {
        AgentSessionState::new(
            1,
            "chat".into(),
            PathBuf::from("/workspace"),
            ProviderId::Codex,
            None,
            None,
            "New chat".into(),
        )
    }

    #[test]
    fn removing_a_queued_prompt_keeps_the_others_in_order() {
        let mut session = new_chat();
        let first = session.prompt_queue.enqueue("First".into(), Vec::new());
        let second = session.prompt_queue.enqueue("Second".into(), Vec::new());
        let third = session.prompt_queue.enqueue("Third".into(), Vec::new());

        session.mark_unasked(second, true);
        assert!(session.remove_queued_prompt(second));
        assert!(session.unasked_prompts.is_empty());
        assert!(!session.remove_queued_prompt(second));
        let ids: Vec<u64> = session.prompt_queue.iter().map(|item| item.id).collect();
        assert_eq!(ids, vec![first, third]);
    }

    #[test]
    fn removing_the_send_now_target_clears_the_pending_send() {
        let mut session = new_chat();
        let first = session.prompt_queue.enqueue("First".into(), Vec::new());
        let second = session.prompt_queue.enqueue("Second".into(), Vec::new());

        session.send_now = Some(second);
        assert!(session.remove_queued_prompt(first));
        assert_eq!(session.send_now, Some(second));
        assert!(session.remove_queued_prompt(second));
        assert_eq!(session.send_now, None);
        assert!(session.prompt_queue.is_empty());
    }
}
