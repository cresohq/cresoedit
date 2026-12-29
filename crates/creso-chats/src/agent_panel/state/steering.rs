//! Queued messages steered into the running turn.

use std::sync::Arc;

use creso_agents::{ChatMessage, ChatMessageRole, QueuedPrompt, SteerOutcome, ToolCallInfo};

use super::AgentSessionState;

/// The running turn once a message was steered into it. The agent's replies continue in a new
/// assistant message below the steered one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SteeredTurn {
    /// Index of the turn's first message: tool calls still running are found from here on.
    first_index: usize,
    /// The prompt that started the turn; it keeps the turn's Codex checkpoint.
    prompt_message_id: Option<u64>,
}

impl AgentSessionState {
    /// Applies the agent's answer to a steer. Returns `true` when the prompt went back to the
    /// head of the queue, to be sent as the next prompt.
    pub fn finish_steer(&mut self, prompt_id: u64, outcome: SteerOutcome) -> bool {
        let Some(index) = self
            .pending_steers
            .iter()
            .position(|prompt| prompt.id == prompt_id)
        else {
            return false;
        };
        let prompt = self.pending_steers.remove(index);
        self.setup
            .steer_finished(prompt_id, matches!(outcome, SteerOutcome::Injected));
        match outcome {
            SteerOutcome::Injected => {
                // The turn allows no more than each of its messages does.
                if !self.unasked_prompts.contains(&prompt.id) {
                    self.unasked = None;
                }
                self.mark_unasked(prompt.id, false);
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
    pub fn requeue_pending_steers(&mut self) {
        for prompt in std::mem::take(&mut self.pending_steers).into_iter().rev() {
            self.setup.steer_finished(prompt.id, false);
            self.prompt_queue.requeue_front(prompt);
        }
    }

    /// Adds the steered prompt as a user message where the agent took it.
    pub fn push_steered_message(&mut self, prompt: QueuedPrompt) {
        if self.run_state.is_busy() && self.steered_turn.is_none() {
            let prompt_index = self
                .messages
                .iter()
                .rposition(|message| message.is_turn_prompt());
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
    pub fn steered_turn_tool_call(&mut self, call_id: &str) -> Option<&mut ToolCallInfo> {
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
    pub fn turn_prompt_mut(&mut self) -> Option<&mut ChatMessage> {
        let turn_prompt = self.steered_turn.and_then(|turn| turn.prompt_message_id);
        let message = self.messages.iter_mut().rfind(|message| {
            turn_prompt.map_or_else(|| message.is_turn_prompt(), |id| message.id == id)
        })?;
        Some(Arc::make_mut(message))
    }
}

#[cfg(test)]
mod tests;
