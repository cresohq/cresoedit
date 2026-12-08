//! Removing waiting prompts from a chat's queue.

use super::AgentSessionState;

impl AgentSessionState {
    /// Removes queued prompt `id` and clears a pending "Send now" that pointed to it, so the
    /// queue does not wait for a message that is gone. Returns whether the prompt was queued.
    pub(crate) fn remove_queued_prompt(&mut self, id: u64) -> bool {
        if self.send_now == Some(id) {
            self.send_now = None;
        }
        self.prompt_queue.remove(id).is_some()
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

        assert!(session.remove_queued_prompt(second));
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
