use creso_agents::{AgentRunState, QueuedPrompt};

use crate::agent_panel::{AgentSessionRef, AgentSessionState};

impl<'a> AgentSessionRef<'a> {
    pub(in crate::agent_panel::conversation) fn connecting_prompt(
        self,
    ) -> Option<&'a QueuedPrompt> {
        connecting_prompt(self.state, self.ui.queue_edit.as_ref().map(|edit| edit.id))
    }
}

fn connecting_prompt(
    session: &AgentSessionState,
    edited_prompt_id: Option<u64>,
) -> Option<&QueuedPrompt> {
    if session.run_state != AgentRunState::Connecting || !session.hub_connected {
        return None;
    }
    // Keep an open queue editor visible if its message becomes next in line.
    session
        .next_queued_prompt()
        .filter(|item| Some(item.id) != edited_prompt_id)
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
    fn only_the_next_prompt_appears_in_the_timeline_while_connecting() {
        let mut session = new_chat();
        assert!(connecting_prompt(&session, None).is_none());

        let first = session.prompt_queue.enqueue("First".into(), Vec::new());
        let second = session.prompt_queue.enqueue("Second".into(), Vec::new());
        assert_eq!(connecting_prompt(&session, None).map(|p| p.id), Some(first));
        assert!(connecting_prompt(&session, Some(first)).is_none());

        session.send_now = Some(second);
        assert_eq!(
            connecting_prompt(&session, None).map(|p| p.id),
            Some(second)
        );
        session.prompt_queue.remove(second);
        session.send_now = None;
        assert_eq!(connecting_prompt(&session, None).map(|p| p.id), Some(first));
        assert_eq!(session.messages.len(), 0);
    }

    #[test]
    fn leaving_the_connecting_state_hides_the_preview_and_keeps_unsent_prompts() {
        let mut session = new_chat();
        let first = session.prompt_queue.enqueue("First".into(), Vec::new());
        for state in [
            AgentRunState::Idle,
            AgentRunState::Working,
            AgentRunState::WaitingForApproval,
            AgentRunState::Error,
        ] {
            session.run_state = state;
            assert!(connecting_prompt(&session, None).is_none());
            assert_eq!(session.next_queued_prompt().map(|p| p.id), Some(first));
        }

        session.run_state = AgentRunState::Connecting;
        session.hub_connected = false;
        assert!(connecting_prompt(&session, None).is_none());
    }
}
