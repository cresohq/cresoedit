//! Requests waiting for an answer, and the ids whose late answers are still tolerated.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Receiver, SyncSender};

use super::result_line::RawAnswer;
use crate::ExtensionError;

/// Answer delivered to one waiting caller: the value as JSON text, parsed by the caller.
pub(super) type Outcome = Result<RawAnswer, ExtensionError>;

/// What happened to an answer.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Delivery {
    /// A caller was waiting for it.
    Delivered,
    /// The caller gave up earlier; the answer is dropped.
    Late,
    /// The id was never sent, already answered, or forgotten: a protocol violation.
    Unknown,
}

#[derive(Debug)]
pub(super) struct Pending {
    last_id: u64,
    max: usize,
    /// The callers, with the largest answer each accepts in bytes.
    waiting: HashMap<u64, (SyncSender<Outcome>, usize)>,
    abandoned: VecDeque<u64>,
}

impl Pending {
    pub(super) fn new(max: usize) -> Self {
        Self {
            last_id: 0,
            max: max.max(1),
            waiting: HashMap::new(),
            abandoned: VecDeque::new(),
        }
    }

    /// Reserves the next id. Each id gets its own one-slot channel, so an answer never blocks
    /// the reader, even when nobody collects it. Abandoned requests count against the limit
    /// until their late answer arrives, because the extension still works on them. `limit` is
    /// the largest answer in bytes.
    pub(super) fn begin(
        &mut self,
        limit: usize,
    ) -> Result<(u64, Receiver<Outcome>), ExtensionError> {
        if self.waiting.len() + self.abandoned.len() >= self.max {
            return Err(ExtensionError::Busy);
        }
        self.last_id = self.last_id.wrapping_add(1);
        let (sender, receiver) = mpsc::sync_channel(1);
        self.waiting.insert(self.last_id, (sender, limit));
        Ok((self.last_id, receiver))
    }

    /// Largest answer to `id` in bytes. Nobody reads the late ones.
    pub(super) fn limit(&self, id: u64) -> usize {
        self.waiting
            .get(&id)
            .map_or(creso_extension_api::session::MAX_REPLY, |(_, limit)| *limit)
    }

    /// Forgets a request that was never sent.
    pub(super) fn unsend(&mut self, id: u64) {
        self.waiting.remove(&id);
    }

    /// Stops waiting for `id`. Returns whether it was still waiting, i.e. whether the extension
    /// should be told to cancel it.
    pub(super) fn abandon(&mut self, id: u64) -> bool {
        if self.waiting.remove(&id).is_none() {
            return false;
        }
        self.abandoned.push_back(id);
        true
    }

    /// Hands an answer to its caller.
    pub(super) fn complete(&mut self, id: u64, outcome: Outcome) -> Delivery {
        if let Some((sender, _)) = self.waiting.remove(&id) {
            // The caller may have dropped its receiver a moment ago; that is not an error.
            let _ = sender.try_send(outcome);
            return Delivery::Delivered;
        }
        match self.abandoned.iter().position(|&other| other == id) {
            Some(index) => {
                self.abandoned.remove(index);
                Delivery::Late
            }
            None => Delivery::Unknown,
        }
    }

    /// Ends every waiting request with an error from `reason`.
    pub(super) fn fail_all(&mut self, reason: impl Fn() -> ExtensionError) {
        for (_, (sender, _)) in self.waiting.drain() {
            let _ = sender.try_send(Err(reason()));
        }
        self.abandoned.clear();
    }

    /// Whether a caller still waits for `id`.
    pub(super) fn is_waiting(&self, id: u64) -> bool {
        self.waiting.contains_key(&id)
    }

    pub(super) fn waiting(&self) -> usize {
        self.waiting.len()
    }
}

#[cfg(test)]
mod tests {
    use super::super::result_line::null;
    use super::*;

    #[test]
    fn answers_reach_callers_once_and_late_answers_are_tolerated_once() -> Result<(), ExtensionError>
    {
        let mut pending = Pending::new(2);
        let (first, first_rx) = pending.begin(1)?;
        let (second, _second_rx) = pending.begin(1)?;
        assert!(matches!(pending.begin(1), Err(ExtensionError::Busy)));
        let one = serde_json::value::to_raw_value(&1).map_err(ExtensionError::Request)?;
        assert_eq!(pending.complete(first, Ok(one)), Delivery::Delivered);
        assert!(matches!(first_rx.try_recv(), Ok(Ok(value)) if value.get() == "1"));
        assert_eq!(pending.complete(first, Ok(null())), Delivery::Unknown);
        assert!(pending.abandon(second));
        assert!(!pending.abandon(second));
        assert_eq!(pending.complete(second, Ok(null())), Delivery::Late);
        assert_eq!(pending.complete(second, Ok(null())), Delivery::Unknown);
        assert_eq!(pending.complete(second + 1, Ok(null())), Delivery::Unknown);
        let (third, third_rx) = pending.begin(1)?;
        pending.unsend(third);
        assert_eq!(pending.complete(third, Ok(null())), Delivery::Unknown);
        assert!(third_rx.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn failing_ends_every_waiting_caller_and_the_abandoned_list() -> Result<(), ExtensionError> {
        let mut pending = Pending::new(8);
        let (_, rx) = pending.begin(1)?;
        let (old, _) = pending.begin(1)?;
        pending.abandon(old);
        pending.fail_all(|| ExtensionError::Stopped);
        assert!(matches!(rx.try_recv(), Ok(Err(ExtensionError::Stopped))));
        assert_eq!(pending.waiting(), 0);
        assert_eq!(pending.complete(old, Ok(null())), Delivery::Unknown);
        Ok(())
    }

    #[test]
    fn abandoned_requests_count_against_the_limit_until_answered() -> Result<(), ExtensionError> {
        let mut pending = Pending::new(2);
        let (first, _) = pending.begin(1)?;
        let (second, _) = pending.begin(1)?;
        pending.abandon(first);
        pending.abandon(second);
        assert!(matches!(pending.begin(1), Err(ExtensionError::Busy)));
        assert_eq!(pending.complete(first, Ok(null())), Delivery::Late);
        let (third, _) = pending.begin(1)?;
        assert!(third > second);
        Ok(())
    }
}
