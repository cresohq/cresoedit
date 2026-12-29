//! Restarting an agent that applies a picked model only fully when it starts.

use std::time::SystemTime;

use super::AgentSessionState;

/// A restart that is due before the chat's next prompt.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelRestart {
    /// The picked model, kept because an agent that is still connecting reports its old one.
    picked: Option<String>,
    /// A queued prompt waits for the restart, so the chat is not done yet.
    pub holds_queue: bool,
}

impl AgentSessionState {
    /// Records that the running agent has to start again for the picked model `model`. An agent
    /// that is not running starts on it anyway.
    pub fn restart_for_model(&mut self, model: Option<String>) {
        if self.hub_connected {
            self.model_restart.picked = model;
        }
    }

    /// Whether the agent has to start again before the next prompt, and can.
    pub fn is_model_restart_due(&self, now: SystemTime) -> bool {
        self.model_restart.picked.is_some() && self.can_restart_before_prompt(now)
    }

    /// The agent stopped or starts again: the next one runs on the picked model.
    pub fn settle_model_restart(&mut self) {
        if let Some(model) = std::mem::take(&mut self.model_restart).picked {
            self.selected_model = Some(model);
        }
    }

    /// Idle and connected, and starting the CLI again before the next prompt loses nothing.
    pub fn can_restart_before_prompt(&self, now: SystemTime) -> bool {
        !self.ephemeral
            && self.can_park_subprocess(now)
            && self.pending_permission.is_none()
            && self.pending_plan.is_none()
            && (self.remote_session_id.is_some() || self.messages.is_empty())
    }
}

#[cfg(test)]
mod tests;
