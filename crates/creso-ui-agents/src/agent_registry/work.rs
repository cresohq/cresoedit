//! Whether agents work, for keeping the computer awake.

use std::time::SystemTime;

use creso_agents::WAKEUP_GRACE;

use super::{AgentRegistry, WorkspaceAgentRuntime};

/// How long the work of agents lasts, ordered from none to open-ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AgentWork {
    /// No turn runs and nothing is pending.
    None,
    /// Agents only wait for a wake-up they scheduled. It counts until this time, and no event
    /// follows when it passes.
    Until(SystemTime),
    /// A turn runs or waits for an approval, or background tasks run.
    Running,
}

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
                if !session.background.tasks().is_empty() {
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
}

#[cfg(test)]
mod tests;
