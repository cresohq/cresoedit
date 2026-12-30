//! What a client has of a transcript.
//!
//! Finished messages are shared, so comparing them is comparing pointers: a message that changes
//! is copied first while somebody shares it. The message being written is never kept here, or
//! each added word would copy it; its length and its other parts are remembered instead.

use std::sync::Arc;

use creso_agents::ChatMessage;
use creso_chats_client::protocol::{ChatChange, MessageUpdate};

use crate::agent_panel::state::MessageLog;
use crate::revision::Revision;

/// The transcript as the client has it.
#[derive(Debug)]
pub(in crate::clients) struct Transcript {
    revision: Revision,
    finished: Vec<Arc<ChatMessage>>,
    /// The message being written, after all others.
    open: Option<Open>,
}

/// A message that is being written.
#[derive(Debug)]
struct Open {
    text: Seen,
    thinking: Seen,
    /// The message without its text.
    rest: ChatMessage,
}

/// Text the client has: how long it is, and a hash that grows with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    len: usize,
    hash: u64,
}

impl Seen {
    fn of(text: &str) -> Self {
        // FNV-1a: the hash of a longer text follows from that of its beginning.
        let empty = Self {
            len: 0,
            hash: 0xcbf2_9ce4_8422_2325,
        };
        empty.and(text)
    }

    fn and(self, added: &str) -> Self {
        let hash = added.bytes().fold(self.hash, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        Self {
            len: self.len.saturating_add(added.len()),
            hash,
        }
    }

    /// Whether `text` still begins with what the client has.
    fn begins(self, text: &str) -> bool {
        text.get(..self.len).map(Self::of) == Some(self)
    }
}

/// A copy the client can own: sharing it would make the logic copy it at the next word.
fn own_copy(message: &ChatMessage) -> Arc<ChatMessage> {
    Arc::new(message.clone())
}

impl Open {
    fn new(message: &ChatMessage) -> Self {
        Self {
            text: Seen::of(&message.text),
            thinking: Seen::of(&message.thinking),
            rest: ChatMessage {
                text: String::new(),
                thinking: String::new(),
                tool_calls: message.tool_calls.clone(),
                context_chips: message.context_chips.clone(),
                checkpoint: message.checkpoint.clone(),
                plan: message.plan.clone(),
                ..*message
            },
        }
    }

    /// Reports the text that was added. Returns `false` when it is not that simple.
    fn add_text(&mut self, message: &ChatMessage, report: &mut impl FnMut(ChatChange)) -> bool {
        if (self.text.len, self.thinking.len) == (message.text.len(), message.thinking.len()) {
            return true;
        }
        let (Some(text), Some(thinking)) = (
            message.text.get(self.text.len..),
            message.thinking.get(self.thinking.len..),
        ) else {
            return false;
        };
        self.text = self.text.and(text);
        self.thinking = self.thinking.and(thinking);
        report(ChatChange::Text {
            id: message.id,
            text: text.to_owned(),
            thinking: thinking.to_owned(),
        });
        true
    }

    /// Reports everything but the text. Returns `false` when the message has to be sent whole.
    fn update(&mut self, message: &ChatMessage, report: &mut impl FnMut(ChatChange)) -> bool {
        let rest = &mut self.rest;
        if message.tool_calls.len() < rest.tool_calls.len()
            || message.role != rest.role
            || message.provider != rest.provider
            || message.created_at_secs != rest.created_at_secs
            || message.context_chips != rest.context_chips
        {
            return false;
        }
        let mut tool_calls = Vec::new();
        for (place, call) in message.tool_calls.iter().enumerate() {
            match rest.tool_calls.get_mut(place) {
                Some(known) if known == call => continue,
                Some(known) => known.clone_from(call),
                None => rest.tool_calls.push(call.clone()),
            }
            tool_calls.push((place, call.clone()));
        }
        if !tool_calls.is_empty()
            || rest.plan != message.plan
            || rest.checkpoint != message.checkpoint
        {
            rest.plan.clone_from(&message.plan);
            rest.checkpoint.clone_from(&message.checkpoint);
            report(ChatChange::Update(Box::new(MessageUpdate {
                id: message.id,
                tool_calls,
                plan: message.plan.clone(),
                checkpoint: message.checkpoint.clone(),
            })));
        }
        true
    }
}

impl Transcript {
    /// The transcript a client gets first, and what to remember of it.
    pub(in crate::clients) fn new(log: &MessageLog) -> (Self, Vec<Arc<ChatMessage>>) {
        let mut transcript = Self {
            revision: log.revision(),
            finished: Vec::with_capacity(log.len()),
            open: None,
        };
        let mut messages = Vec::with_capacity(log.len());
        transcript.add(log, &mut |message| messages.push(message));
        (transcript, messages)
    }

    /// Sends the messages after the known ones.
    fn add(&mut self, log: &MessageLog, send: &mut impl FnMut(Arc<ChatMessage>)) {
        for (place, message) in log.iter().enumerate().skip(self.finished.len()) {
            if message.is_streaming && place + 1 == log.len() {
                self.open = Some(Open::new(message));
                send(own_copy(message));
            } else {
                self.finished.push(Arc::clone(message));
                send(Arc::clone(message));
            }
        }
    }

    pub(in crate::clients) fn catch_up(
        &mut self,
        log: &MessageLog,
        report: &mut impl FnMut(ChatChange),
    ) {
        if self.revision == log.revision() {
            let Some((open, message)) = self.open.as_mut().zip(log.last()) else {
                return;
            };
            if !open.add_text(message, report) {
                *open = Open::new(message);
                report(ChatChange::Message(own_copy(message)));
            }
            return;
        }
        self.revision = log.revision();
        self.compare_finished(log, report);
        self.compare_open(log, report);
        self.add(log, &mut |message| report(ChatChange::Message(message)));
    }

    /// Reports finished messages that changed or are gone.
    fn compare_finished(&mut self, log: &MessageLog, report: &mut impl FnMut(ChatChange)) {
        let mut kept = 0_usize;
        for (known, message) in self.finished.iter_mut().zip(log.iter()) {
            if known.id != message.id {
                break;
            }
            // A message that is written again counts as a new one with a known id.
            if message.is_streaming && kept + 1 == log.len() {
                break;
            }
            if !Arc::ptr_eq(known, message) {
                *known = Arc::clone(message);
                report(ChatChange::Message(Arc::clone(message)));
            }
            kept += 1;
        }
        if kept < self.finished.len() {
            self.finished.truncate(kept);
            self.open = None;
            report(ChatChange::Keep(kept));
        }
    }

    /// Reports what became of the message that was being written.
    fn compare_open(&mut self, log: &MessageLog, report: &mut impl FnMut(ChatChange)) {
        let Some(mut open) = self.open.take() else {
            return;
        };
        let place = self.finished.len();
        let Some(message) = log.get(place).filter(|message| message.id == open.rest.id) else {
            report(ChatChange::Keep(place));
            return;
        };
        let last = place + 1 == log.len();
        // Not only added text may have changed. A message that is not the known one with more
        // goes out whole, as a new one with a known id.
        let grew = open.text.begins(&message.text) && open.thinking.begins(&message.thinking);
        if !grew || !open.add_text(message, report) || !open.update(message, report) {
            return;
        }
        if message.is_streaming && last {
            self.open = Some(open);
        } else {
            self.finished.push(Arc::clone(message));
            if message.is_streaming {
                report(ChatChange::Message(Arc::clone(message)));
            } else {
                report(ChatChange::Complete {
                    id: message.id,
                    answer_start: message.answer_start,
                    shared: Some(Arc::clone(message)),
                });
            }
        }
    }
}
