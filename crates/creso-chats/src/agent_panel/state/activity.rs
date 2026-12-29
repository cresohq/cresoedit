//! What a chat does right now, for its label.

use std::time::SystemTime;

use creso_agents::{AgentRunState, ToolCallStatus};

use super::AgentSessionState;

/// What a chat does, for its label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity<'a> {
    Ready,
    Connecting,
    Working,
    Thinking,
    Writing,
    /// A tool runs; with its description, if the agent sent one.
    Tool(Option<&'a str>),
    WaitingForApproval,
    WaitingForLimit,
    /// The agent works in the background.
    Background,
    Error,
}

impl AgentSessionState {
    /// What the chat does right now.
    pub fn activity(&self, now: SystemTime) -> Activity<'_> {
        if self.usage_limit_continue.is_some() {
            return Activity::WaitingForLimit;
        }
        match self.run_state {
            AgentRunState::Idle if self.has_background_work(now) => Activity::Background,
            AgentRunState::Idle => Activity::Ready,
            AgentRunState::Connecting => Activity::Connecting,
            AgentRunState::WaitingForApproval => Activity::WaitingForApproval,
            AgentRunState::Error => Activity::Error,
            AgentRunState::Working => {
                let Some(message) = self.messages.last().filter(|m| m.is_streaming) else {
                    return Activity::Working;
                };
                let running = message.tool_calls.iter().rev().find(|tool| {
                    matches!(
                        tool.status,
                        ToolCallStatus::Pending | ToolCallStatus::Running
                    )
                });
                if let Some(tool) = running {
                    let mut labels = [tool.summary.as_str(), tool.name.as_str()].into_iter();
                    return Activity::Tool(labels.find(|label| !label.trim().is_empty()));
                }
                if !message.text.is_empty() && !self.text_needs_break {
                    Activity::Writing
                } else if !message.thinking.is_empty() {
                    Activity::Thinking
                } else {
                    Activity::Working
                }
            }
        }
    }
}
