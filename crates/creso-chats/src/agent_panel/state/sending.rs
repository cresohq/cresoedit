//! A message on its way to the agent: it is sent only once the chat with it is saved.

use creso_agents::{AgentRunState, ChatMessageRole, ContextAttachment, QueuedPrompt};

use super::AgentSessionState;

/// Where the last message to the agent is.
#[derive(Debug, Default)]
pub(crate) enum Delivery {
    #[default]
    None,
    /// The chat is being saved with it.
    Saving(Outgoing),
    /// The agent got it and did not react yet.
    Sent(u64),
}

/// A message that is sent once the chat is saved.
#[derive(Debug)]
pub(crate) struct Outgoing {
    pub(crate) message: u64,
    /// What the agent gets: the message with what goes along with it.
    pub(crate) wire: (String, Vec<ContextAttachment>),
    /// The guidance on delegating goes along.
    pub(crate) guidance: bool,
    /// The result of proposed setup changes that goes along.
    pub(crate) setup_result: Option<String>,
}

impl AgentSessionState {
    /// The message to send now that the chat with it is saved. `None` when it was given up.
    pub(crate) fn take_outgoing(&mut self, message: u64) -> Option<Outgoing> {
        match std::mem::take(&mut self.delivery) {
            Delivery::Saving(outgoing) if outgoing.message == message => Some(outgoing),
            other => {
                self.delivery = other;
                None
            }
        }
    }

    /// Gives up the message that is not sent yet. It stays in the chat. Returns whether there was
    /// one.
    pub(crate) fn give_up_sending(&mut self) -> bool {
        match std::mem::take(&mut self.delivery) {
            Delivery::Saving(outgoing) => {
                self.settled.push(outgoing.message);
                true
            }
            other => {
                self.delivery = other;
                false
            }
        }
    }

    /// Takes a message that could not be sent out of the chat. The user's goes back to the head of
    /// the queue, where nothing is lost.
    pub(crate) fn take_back(&mut self, message: u64) {
        let place = self.messages.iter().rposition(|other| other.id == message);
        let Some(taken) = place.and_then(|place| self.messages.get(place)).cloned() else {
            return;
        };
        self.messages.retain(|other| other.id != message);
        if taken.role == ChatMessageRole::User {
            let prompt = self
                .prompt_queue
                .enqueue_front(taken.text.clone(), taken.context_chips.clone());
            let unasked = self.unasked.take().is_some();
            self.mark_unasked(prompt, unasked);
        }
        self.settled.push(message);
    }

    /// The program ends in order: the agent has what it was given, and what it was not given waits
    /// in the queue.
    pub(crate) fn settle_for_end(&mut self) {
        match std::mem::take(&mut self.delivery) {
            Delivery::None => {}
            Delivery::Saving(outgoing) => {
                self.take_back(outgoing.message);
                self.run_state = AgentRunState::Idle;
            }
            Delivery::Sent(message) => self.settled.push(message),
        }
    }

    /// Notes that the agent has the last message once it reacted to it. Returns whether that is
    /// news to save.
    pub(crate) fn confirm_sent(&mut self) -> bool {
        let Delivery::Sent(message) = self.delivery else {
            return false;
        };
        let reacted = self.run_state != AgentRunState::Working
            || self.messages.last().is_none_or(|last| last.id != message);
        if reacted {
            self.delivery = Delivery::None;
            self.settled.push(message);
        }
        reacted
    }

    /// Messages the agent has, or the user decided about, since the chat was saved last.
    pub(crate) fn take_settled(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.settled)
    }

    pub(crate) const fn has_settled(&self) -> bool {
        !self.settled.is_empty()
    }

    /// Drops the question whether `message` arrived. With `again`, the message is taken out of the
    /// chat to be sent once more.
    pub(crate) fn settle_sent(&mut self, message: u64, again: bool) -> Option<QueuedPrompt> {
        let place = self.being_sent.iter().position(|id| *id == message)?;
        self.being_sent.remove(place);
        self.settled.push(message);
        let place = again.then(|| self.messages.iter().position(|other| other.id == message));
        let taken = place.flatten().and_then(|place| self.messages.get(place))?;
        let prompt = QueuedPrompt {
            id: message,
            text: taken.text.clone(),
            attachments: taken.context_chips.clone(),
        };
        self.messages.retain(|other| other.id != message);
        Some(prompt)
    }
}
