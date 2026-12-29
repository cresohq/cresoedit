//! What the manager is working on: it only ends, or hands over, once nothing is left.
//!
//! Besides work there are reasons to stay ([`StayGuard`]): they keep the manager running, but the
//! next version can take them over.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::{oneshot, watch};

/// Works named in one report; the rest is only counted.
const MAX_REPORTED: usize = 20;
/// Characters of a title or kind, so that a report always fits into a message.
const MAX_TEXT_CHARS: usize = 200;

/// Something that keeps the manager running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    /// A name for the program, such as `answer` or `question`; the client words it.
    pub kind: String,
    /// What the user knows it by, such as the title of a chat.
    pub title: String,
}

impl Work {
    /// Work of the given kind. Very long texts are cut.
    #[must_use]
    pub fn new(kind: &str, title: &str) -> Self {
        let cut = |text: &str| text.chars().take(MAX_TEXT_CHARS).collect();
        Self {
            kind: cut(kind),
            title: cut(title),
        }
    }
}

/// What a manager is still working on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkReport {
    /// The oldest works, at most 20.
    pub work: Vec<Work>,
    /// How many there are in all.
    pub total: usize,
}

/// The manager is about to end and takes no more work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the chat manager is ending")]
pub struct Ending;

#[derive(Debug, Default)]
struct State {
    next: u64,
    running: BTreeMap<u64, Work>,
    /// How many reasons there are to stay without work.
    stays: usize,
    ending: bool,
}

/// The manager could end now. Whoever knows what works decides ([`crate::Service::may_end`]).
#[derive(Debug)]
#[must_use = "without a decision the manager goes on"]
pub struct MayEnd {
    jobs: Jobs,
    /// Another manager follows: a reason to stay does not count.
    only_work: bool,
    decided: oneshot::Sender<bool>,
}

impl MayEnd {
    /// Returns whether the manager ends: nothing is left that it was told of. No work can begin
    /// from then on.
    #[expect(clippy::must_use_candidate, reason = "the manager hears it anyway")]
    pub fn decide(self) -> bool {
        let ends = if self.only_work {
            self.jobs.end_if_done()
        } else {
            self.jobs.end_if_empty()
        };
        // The manager may have been asked to end meanwhile.
        let _ = self.decided.send(ends);
        ends
    }
}

/// The works of one manager; clones share them.
#[derive(Debug, Clone)]
pub(crate) struct Jobs {
    state: Arc<Mutex<State>>,
    changes: watch::Sender<()>,
}

impl Jobs {
    pub(crate) fn new() -> Self {
        Self {
            state: Arc::default(),
            changes: watch::Sender::new(()),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn begin(&self, work: Work) -> Result<WorkGuard, Ending> {
        let id = {
            let mut state = self.state();
            if state.ending {
                return Err(Ending);
            }
            state.next += 1;
            let id = state.next;
            state.running.insert(id, work);
            id
        };
        self.changes.send_replace(());
        Ok(WorkGuard {
            jobs: self.clone(),
            id,
        })
    }

    pub(crate) fn stay(&self) -> Result<StayGuard, Ending> {
        {
            let mut state = self.state();
            if state.ending {
                return Err(Ending);
            }
            state.stays += 1;
        }
        Ok(StayGuard(self.clone()))
    }

    /// Whether nothing works: another manager could go on.
    pub(crate) fn nothing_works(&self) -> bool {
        self.state().running.is_empty()
    }

    /// Whether there is no reason to run.
    pub(crate) fn is_empty(&self) -> bool {
        let state = self.state();
        state.running.is_empty() && state.stays == 0
    }

    /// Lets somebody decide whether the manager ends, and waits for that.
    pub(crate) fn may_end(&self, only_work: bool) -> (MayEnd, oneshot::Receiver<bool>) {
        let (decided, decision) = oneshot::channel();
        let ask = MayEnd {
            jobs: self.clone(),
            only_work,
            decided,
        };
        (ask, decision)
    }

    /// Takes no more work from now on, unless there is still a reason to run.
    fn end_if_empty(&self) -> bool {
        let mut state = self.state();
        state.ending |= state.running.is_empty() && state.stays == 0;
        state.ending
    }

    /// Takes no more work from now on, unless something still runs.
    fn end_if_done(&self) -> bool {
        let mut state = self.state();
        state.ending |= state.running.is_empty();
        state.ending
    }

    /// Takes no more work from now on, whatever still runs.
    pub(crate) fn end(&self) {
        self.state().ending = true;
    }

    pub(crate) fn report(&self) -> WorkReport {
        let state = self.state();
        WorkReport {
            work: state.running.values().take(MAX_REPORTED).cloned().collect(),
            total: state.running.len(),
        }
    }

    /// Wakes up whenever work begins or ends.
    pub(crate) fn changes(&self) -> watch::Receiver<()> {
        self.changes.subscribe()
    }
}

/// Keeps the manager running until it is dropped, but lets another one take its place.
#[derive(Debug)]
#[must_use = "the manager may end when this is dropped"]
pub struct StayGuard(Jobs);

impl Drop for StayGuard {
    fn drop(&mut self) {
        let mut state = self.0.state();
        state.stays = state.stays.saturating_sub(1);
        drop(state);
        self.0.changes.send_replace(());
    }
}

/// Keeps the manager running until it is dropped.
#[derive(Debug)]
#[must_use = "the work ends when this is dropped"]
pub struct WorkGuard {
    jobs: Jobs,
    id: u64,
}

impl Drop for WorkGuard {
    fn drop(&mut self) {
        self.jobs.state().running.remove(&self.id);
        self.jobs.changes.send_replace(());
    }
}

#[cfg(test)]
mod tests {
    use super::{Ending, Jobs, MAX_REPORTED, Work};

    #[test]
    fn it_ends_only_without_work() -> Result<(), Ending> {
        let jobs = Jobs::new();
        let answer = jobs.begin(Work::new("answer", "A chat"))?;
        assert!(!jobs.end_if_done());
        drop(answer);
        assert!(jobs.end_if_done());
        assert_eq!(jobs.begin(Work::new("answer", "Late")).err(), Some(Ending));
        Ok(())
    }

    #[test]
    fn a_reason_to_stay_lets_another_one_take_over() -> Result<(), Ending> {
        let jobs = Jobs::new();
        let phone = jobs.stay()?;
        assert!(!jobs.is_empty() && !jobs.end_if_empty());
        assert!(jobs.nothing_works() && jobs.report().total == 0);
        drop(phone);
        assert!(jobs.end_if_empty());
        assert!(jobs.stay().is_err());
        Ok(())
    }

    #[test]
    fn a_report_stays_small() -> Result<(), Ending> {
        let jobs = Jobs::new();
        let long = "ä".repeat(10_000);
        let running = (0..100)
            .map(|_| jobs.begin(Work::new("answer", &long)))
            .collect::<Result<Vec<_>, _>>()?;
        let report = jobs.report();
        assert_eq!(report.total, running.len());
        assert_eq!(report.work.len(), MAX_REPORTED);
        assert!(report.work.iter().all(|work| work.title.len() < 1000));
        Ok(())
    }
}
