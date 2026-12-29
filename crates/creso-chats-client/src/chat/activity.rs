//! What a chat does right now, for its label.

use std::time::SystemTime;

use creso_agents::{AgentRunState, ChatMessage, ToolCallStatus};
use serde::{Deserialize, Serialize};

use super::ChatInfo;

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

/// What the message being written shows of the running turn. Lists of chats get it without the
/// message.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    #[default]
    Working,
    Thinking,
    Writing,
    /// A tool runs; with its description, if the agent sent one.
    Tool(Option<String>),
}

impl Step {
    /// The step `last`, the last message of a chat, shows. After a tool, `text_ended`: the text
    /// written so far does not go on.
    #[must_use]
    pub fn of(last: Option<&ChatMessage>, text_ended: bool) -> Self {
        let Some(message) = last.filter(|message| message.is_streaming) else {
            return Self::Working;
        };
        let running = message.tool_calls.iter().rev().find(|tool| {
            matches!(
                tool.status,
                ToolCallStatus::Pending | ToolCallStatus::Running
            )
        });
        if let Some(tool) = running {
            let mut labels = [&tool.summary, &tool.name].into_iter();
            return Self::Tool(labels.find(|label| !label.trim().is_empty()).cloned());
        }
        if !message.text.is_empty() && !text_ended {
            Self::Writing
        } else if !message.thinking.is_empty() {
            Self::Thinking
        } else {
            Self::Working
        }
    }
}

impl ChatInfo {
    /// What the chat does right now, with the `step` of its running turn.
    #[must_use]
    pub fn activity<'a>(&self, step: &'a Step, now: SystemTime) -> Activity<'a> {
        if self.usage_limit_continue.is_some() {
            return Activity::WaitingForLimit;
        }
        match self.run_state {
            AgentRunState::Idle if self.has_background_work(now) => Activity::Background,
            AgentRunState::Idle => Activity::Ready,
            AgentRunState::Connecting => Activity::Connecting,
            AgentRunState::WaitingForApproval => Activity::WaitingForApproval,
            AgentRunState::Error => Activity::Error,
            AgentRunState::Working => match step {
                Step::Working => Activity::Working,
                Step::Thinking => Activity::Thinking,
                Step::Writing => Activity::Writing,
                Step::Tool(label) => Activity::Tool(label.as_deref()),
            },
        }
    }
}
