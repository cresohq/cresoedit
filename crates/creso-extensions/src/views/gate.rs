//! Rate limit for renders that an extension requests on its own.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// What to do with a refresh request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshDecision {
    /// Render now.
    Now,
    /// Render once after this delay; later requests until then are merged into it.
    After(Duration),
    /// A delayed render is already scheduled.
    Merged,
}

/// Allows at most one render per view and interval. Keeps no timers itself.
#[derive(Debug)]
pub struct RefreshGate {
    interval: Duration,
    last: HashMap<String, Instant>,
    scheduled: HashSet<String>,
}

impl RefreshGate {
    /// A gate that allows one render per `interval` and view.
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            last: HashMap::new(),
            scheduled: HashSet::new(),
        }
    }

    /// Decides about a refresh request for `view` at `now`.
    pub fn request(&mut self, view: &str, now: Instant) -> RefreshDecision {
        if self.scheduled.contains(view) {
            return RefreshDecision::Merged;
        }
        let elapsed = self
            .last
            .get(view)
            .map_or(self.interval, |last| now.saturating_duration_since(*last));
        if elapsed >= self.interval {
            self.last.insert(view.to_owned(), now);
            return RefreshDecision::Now;
        }
        self.scheduled.insert(view.to_owned());
        RefreshDecision::After(self.interval.saturating_sub(elapsed))
    }

    /// Records a render of `view` at `now`, including a delayed one that just ran.
    pub fn rendered(&mut self, view: &str, now: Instant) {
        self.scheduled.remove(view);
        self.last.insert(view.to_owned(), now);
    }

    /// Forgets everything, for example when the views were hidden.
    pub fn reset(&mut self) {
        self.last.clear();
        self.scheduled.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bursts_become_one_immediate_and_one_delayed_render() {
        let interval = Duration::from_millis(500);
        let mut gate = RefreshGate::new(interval);
        let start = Instant::now();
        assert_eq!(gate.request("files", start), RefreshDecision::Now);
        let later = start + Duration::from_millis(100);
        assert_eq!(
            gate.request("files", later),
            RefreshDecision::After(Duration::from_millis(400))
        );
        assert_eq!(gate.request("files", later), RefreshDecision::Merged);
        assert_eq!(gate.request("other", later), RefreshDecision::Now);
        let fired = start + interval;
        gate.rendered("files", fired);
        assert!(matches!(
            gate.request("files", fired),
            RefreshDecision::After(_)
        ));
        gate.reset();
        assert_eq!(gate.request("files", fired), RefreshDecision::Now);
    }
}
