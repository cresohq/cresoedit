//! Where the answer of a turn starts in its reply: after the last tool the agent used.

use std::sync::Arc;

use creso_agents::{AgentRunState, ChatMessageRole};

use super::AgentSessionState;

/// What is known of the answer while the reply is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AnswerStart {
    /// Where the text after the last tool starts, in bytes.
    start: usize,
    /// A tool ran since the last text, so the next one starts the answer again.
    tool_ran: bool,
}

impl AnswerStart {
    /// The agent used another tool.
    pub(crate) const fn tool_ran(&mut self) {
        self.tool_ran = true;
    }

    /// `delta` follows the first `written` bytes of the reply.
    pub(crate) fn text_follows(&mut self, written: usize, delta: &str) {
        if self.tool_ran && !delta.trim().is_empty() {
            *self = Self {
                start: written,
                tool_ran: false,
            };
        }
    }
}

impl AgentSessionState {
    /// Notes in the reply where its answer starts. The turn ends now as the agent wanted: a reply
    /// that was stopped, failed, or waits for the user's decision about a plan has no answer.
    pub(crate) fn mark_answer(&mut self) {
        if self.run_state == AgentRunState::Error
            || self.turn_stopped
            || self.pending_plan.is_some()
        {
            return;
        }
        let start = self.answer.start;
        if let Some(last) = self.messages.last_mut().filter(|last| {
            last.is_streaming
                && last.role == ChatMessageRole::Assistant
                && (last.text.get(start..)).is_some_and(|answer| !answer.trim().is_empty())
        }) {
            Arc::make_mut(last).answer_start = Some(start);
        }
    }
}

#[cfg(test)]
mod tests;
