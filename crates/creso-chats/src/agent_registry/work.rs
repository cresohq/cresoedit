//! Whether agents work, for keeping the computer awake.

use std::collections::BTreeMap;
use std::time::SystemTime;

use creso_agents::WAKEUP_GRACE;

use super::{AgentRegistry, WorkspaceAgentRuntime};
pub use creso_chats_client::project::AgentWork;

impl WorkspaceAgentRuntime {
    /// The work of this workspace's chats at `now`.
    #[must_use]
    pub fn work(&self, now: SystemTime) -> AgentWork {
        if self.has_active_work() {
            return AgentWork::Running;
        }
        self.sessions
            .iter()
            .map(|session| {
                if session.background.is_running() {
                    return AgentWork::Running;
                }
                session
                    .background
                    .wakeup(now)
                    .and_then(|wakeup| wakeup.at.checked_add(WAKEUP_GRACE))
                    .map_or(AgentWork::None, AgentWork::Until)
            })
            .max()
            .unwrap_or(AgentWork::None)
    }
}

impl AgentRegistry {
    /// The work of all projects' chats at `now`, with or without a window.
    #[must_use]
    pub fn work(&self, now: SystemTime) -> AgentWork {
        self.workspaces
            .values()
            .map(|runtime| runtime.work(now))
            .max()
            .unwrap_or(AgentWork::None)
    }

    /// The chats an agent works in, by id, with their titles.
    pub(crate) fn busy_chats(&self) -> BTreeMap<String, String> {
        let chats = self
            .workspaces
            .values()
            .flat_map(|runtime| &runtime.sessions);
        chats
            .filter(|chat| chat.run_state.is_busy() || chat.rewinding)
            .map(|chat| (chat.chat_id.clone(), chat.title.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests;
