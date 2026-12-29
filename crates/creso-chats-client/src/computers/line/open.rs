//! What was said to another computer and is not settled.

use std::collections::BTreeMap;

use crate::protocol::{ChatAction, Command, Outcome, Reply, ToLogic};
use crate::words::ChatError;

/// Whether `message` ends something the other computer waits for: a message that is edited, or an
/// image that is read. It waits there until it hears of it, so this is never refused.
pub(super) const fn releases(message: &ToLogic) -> bool {
    matches!(
        message,
        ToLogic::Request {
            command: Command::Chat {
                action: ChatAction::HoldQueued { id: None, .. } | ChatAction::FinishPaste { .. },
                ..
            },
            ..
        }
    )
}

/// The messages that may have to be sent again, by their number.
#[derive(Debug, Default)]
pub(super) struct Open {
    last: u64,
    messages: BTreeMap<u64, Kept>,
}

#[derive(Debug)]
struct Kept {
    message: ToLogic,
    /// It went out at least once, so it may have arrived.
    sent: bool,
    arrived: bool,
}

impl Kept {
    const fn request(&self) -> Option<u64> {
        match self.message {
            ToLogic::Request { number, .. } => Some(number),
            _ => None,
        }
    }
}

impl Open {
    /// Gives `message` its number and keeps it if it is a request. The others only matter to the
    /// connection they are said on.
    pub(super) fn add(&mut self, message: ToLogic) -> u64 {
        self.last += 1;
        if matches!(message, ToLogic::Request { .. }) {
            let kept = Kept {
                message,
                sent: false,
                arrived: false,
            };
            self.messages.insert(self.last, kept);
        }
        self.last
    }

    /// The message `n` cannot be sent.
    pub(super) fn forget(&mut self, n: u64) {
        self.messages.remove(&n);
    }

    /// Everything went out.
    pub(super) fn all_sent(&mut self) {
        for kept in self.messages.values_mut() {
            kept.sent = true;
        }
    }

    /// The other computer has every message up to `last`.
    pub(super) fn arrived(&mut self, last: u64) {
        for (_, kept) in self.messages.range_mut(..=last) {
            kept.arrived = true;
        }
    }

    /// What the other computer does not have, in order.
    pub(super) fn not_arrived(&self) -> Vec<(u64, ToLogic)> {
        let missing = self.messages.iter().filter(|(_, kept)| !kept.arrived);
        missing
            .map(|(n, kept)| (*n, kept.message.clone()))
            .collect()
    }

    /// The requests that may have arrived.
    pub(super) fn sent_requests(&self) -> Vec<u64> {
        let sent = self.messages.values().filter(|kept| kept.sent);
        sent.filter_map(Kept::request).collect()
    }

    pub(super) fn all(&self) -> Vec<u64> {
        self.messages.values().filter_map(Kept::request).collect()
    }

    /// Forgets the requests that never went out, and returns them. Those the other computer waits
    /// for stay.
    pub(super) fn take_unsent(&mut self) -> Vec<u64> {
        let unsent = self
            .messages
            .extract_if(.., |_, kept| !kept.sent && !releases(&kept.message));
        unsent.filter_map(|(_, kept)| kept.request()).collect()
    }

    /// A request has its answer.
    pub(super) fn answered(&mut self, reply: &Reply) {
        self.messages.retain(|_, kept| {
            let answered = kept.request() == Some(reply.request);
            kept.arrived |= answered;
            !answered || matches!(reply.outcome, Outcome::Taken)
        });
    }

    /// The other computer does not know the session any more, but that it did the requests
    /// `done`. Returns what became of all that went out. The others are sent now.
    pub(super) fn settle(&mut self, done: &[u64]) -> Vec<(u64, Result<(), ChatError>)> {
        let sent = self.messages.extract_if(.., |_, kept| kept.sent);
        let sent = sent.filter_map(|(_, kept)| kept.request());
        sent.map(|request| {
            let known = done.contains(&request);
            (request, known.then_some(()).ok_or(ChatError::ComputerLost))
        })
        .collect()
    }
}
