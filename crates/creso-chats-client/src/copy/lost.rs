//! The connection to the logic is gone.

use creso_agents::AgentRunState;

use super::{Applied, ChatsCopy};
use crate::words::ChatError;

impl ChatsCopy {
    /// Everything that was asked gets `error` as its answer.
    ///
    /// What is known stays, so there is something to look at until the next first state, but
    /// nothing works or asks any more: the agents ended with the logic. What was only predicted,
    /// and chats that did not start yet, are gone.
    pub fn connection_lost(&mut self, error: &ChatError) -> Applied {
        let mut applied = Applied::default();
        self.received.set(0);
        self.lost = true;
        for (path, project) in &mut self.projects {
            let known = project.chats.len();
            project.chats.retain(|chat| !chat.chat_id.is_empty());
            let mut changed = project.chats.len() != known;
            for chat in &mut project.chats {
                changed |= chat.withdraw() || chat.run_state.is_busy() || chat.hub_connected;
                if chat.run_state.is_busy() {
                    chat.run_state = AgentRunState::Idle;
                }
                chat.hub_connected = false;
                chat.pending_permission = None;
                chat.pending_plan = None;
            }
            if changed {
                applied.projects.entry(path.clone()).or_default().chats = true;
            }
        }
        let numbers = self.requests.get_mut().give_up().into_iter();
        applied.replies = numbers.map(|number| (number, Err(error.clone()))).collect();
        applied
    }
}
