//! Queued messages steered into the running turn.

use std::sync::Arc;

use creso_agents::{
    AgentRunState, ChatMessage, ChatMessageRole, QueuedPrompt, SteerOutcome, ToolCallInfo,
};

use super::AgentSessionState;

/// The running turn once a message was steered into it. The agent's replies continue in a new
/// assistant message below the steered one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SteeredTurn {
    /// Index of the turn's first message: tool calls still running are found from here on.
    first_index: usize,
    /// The prompt that started the turn; it keeps the turn's Codex checkpoint.
    prompt_message_id: Option<u64>,
}

impl AgentSessionState {
    /// Whether queued messages can be steered into the running turn (the Steer button shows).
    pub(crate) const fn offers_steering(&self) -> bool {
        self.supports_steering
            && self.hub_connected
            && matches!(
                self.run_state,
                AgentRunState::Working | AgentRunState::WaitingForApproval
            )
    }

    /// Whether a steer can go out now: not while a permission answer or "Send now" is pending.
    pub(crate) fn can_steer(&self) -> bool {
        self.offers_steering()
            && self.run_state == AgentRunState::Working
            && self.send_now.is_none()
            && !self.rewinding
            && !self.needs_history_handoff
    }

    /// Takes a queued prompt out of the queue to steer it into the running turn.
    pub(crate) fn take_for_steer(&mut self, id: u64) -> Option<QueuedPrompt> {
        if !self.can_steer() {
            return None;
        }
        let prompt = self.prompt_queue.remove(id)?;
        self.pending_steers.push(prompt.clone());
        Some(prompt)
    }

    /// Applies the agent's answer to a steer. Returns `true` when the prompt went back to the
    /// head of the queue, to be sent as the next prompt.
    pub(crate) fn finish_steer(&mut self, prompt_id: u64, outcome: SteerOutcome) -> bool {
        let Some(index) = self
            .pending_steers
            .iter()
            .position(|prompt| prompt.id == prompt_id)
        else {
            return false;
        };
        let prompt = self.pending_steers.remove(index);
        match outcome {
            SteerOutcome::Injected => {
                self.push_steered_message(prompt);
                false
            }
            SteerOutcome::Requeue => {
                self.prompt_queue.requeue_front(prompt);
                true
            }
        }
    }

    /// Puts steers that will get no answer (the CLI exited or was parked) back into the queue.
    pub(crate) fn requeue_pending_steers(&mut self) {
        for prompt in self.pending_steers.drain(..).rev() {
            self.prompt_queue.requeue_front(prompt);
        }
    }

    /// Adds the steered prompt as a user message where the agent took it.
    fn push_steered_message(&mut self, prompt: QueuedPrompt) {
        if self.run_state.is_busy() && self.steered_turn.is_none() {
            let prompt_index = self
                .messages
                .iter()
                .rposition(|message| message.role == ChatMessageRole::User);
            self.steered_turn = Some(SteeredTurn {
                first_index: prompt_index.unwrap_or(0),
                prompt_message_id: prompt_index
                    .and_then(|index| self.messages.get(index))
                    .map(|message| message.id),
            });
        }
        if let Some(last) = self.messages.last_mut().filter(|last| last.is_streaming) {
            Arc::make_mut(last).is_streaming = false;
        }
        self.text_needs_break = false;
        self.push_message(
            ChatMessageRole::User,
            prompt.text,
            prompt.attachments,
            false,
        );
    }

    /// A tool call of the running turn that started above a steered message, if any.
    pub(crate) fn steered_turn_tool_call(&mut self, call_id: &str) -> Option<&mut ToolCallInfo> {
        let first_index = self.steered_turn?.first_index;
        let message = self
            .messages
            .get_mut(first_index..)?
            .iter_mut()
            .rev()
            .find(|message| {
                message
                    .tool_calls
                    .iter()
                    .any(|tool| tool.call_id == call_id)
            })?;
        Arc::make_mut(message)
            .tool_calls
            .iter_mut()
            .find(|tool| tool.call_id == call_id)
    }

    /// The user message that started the running turn: the latest one, unless messages were
    /// steered into the turn.
    pub(crate) fn turn_prompt_mut(&mut self) -> Option<&mut ChatMessage> {
        let turn_prompt = self.steered_turn.and_then(|turn| turn.prompt_message_id);
        let message = self.messages.iter_mut().rfind(|message| {
            turn_prompt.map_or(message.role == ChatMessageRole::User, |id| message.id == id)
        })?;
        Some(Arc::make_mut(message))
    }
}

#[cfg(test)]
mod tests;
