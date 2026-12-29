//! What the manager is working on: it only ends, or hands over, once nothing is left.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::watch;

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
    ending: bool,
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

    pub(crate) fn is_empty(&self) -> bool {
        self.state().running.is_empty()
    }

    /// Takes no more work from now on, unless something still runs.
    pub(crate) fn end_if_done(&self) -> bool {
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
