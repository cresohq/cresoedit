//! At most one `changed` message per document every [`INTERVAL`].

use std::time::{Duration, Instant};

/// Shortest time between two messages about one document.
pub const INTERVAL: Duration = Duration::from_millis(150);

/// When the next message about one document may go out. Pure: the caller owns the timer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Throttle {
    last_sent: Option<Instant>,
    scheduled: Option<Instant>,
}

impl Throttle {
    /// A change arrived at `now`. Returns when to send it, or `None` when a send is already
    /// scheduled and the change joins it.
    pub fn changed(&mut self, now: Instant) -> Option<Instant> {
        if self.scheduled.is_some() {
            return None;
        }
        let at = self
            .last_sent
            .map_or(now, |last| (last + INTERVAL).max(now));
        self.scheduled = Some(at);
        Some(at)
    }

    /// A message went out at `now` (also the first message after opening).
    pub const fn sent(&mut self, now: Instant) {
        self.last_sent = Some(now);
        self.scheduled = None;
    }

    /// Whether a send is scheduled.
    pub const fn is_scheduled(&self) -> bool {
        self.scheduled.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_within_the_interval_join_one_message() {
        let start = Instant::now();
        let mut throttle = Throttle::default();
        throttle.sent(start);
        let at = |ms| start + Duration::from_millis(ms);
        // The first change waits until the interval since the opening passed.
        assert_eq!(throttle.changed(at(20)), Some(at(150)));
        assert_eq!(throttle.changed(at(60)), None);
        assert_eq!(throttle.changed(at(149)), None);
        assert!(throttle.is_scheduled());
        throttle.sent(at(150));
        // A change long after the last message goes out at once.
        assert_eq!(throttle.changed(at(900)), Some(at(900)));
        throttle.sent(at(900));
        assert_eq!(throttle.changed(at(1000)), Some(at(1050)));
    }

    #[test]
    fn messages_are_never_closer_than_the_interval() {
        let start = Instant::now();
        let mut throttle = Throttle::default();
        let mut sent = Vec::new();
        for ms in (0..2000).step_by(7) {
            let now = start + Duration::from_millis(ms);
            if let Some(due) = throttle.changed(now) {
                // The caller's timer fires at `due`.
                throttle.sent(due);
                sent.push(due);
            }
        }
        assert!(sent.len() > 5);
        assert!(sent.windows(2).all(|pair| match pair {
            [a, b] => *b - *a >= INTERVAL,
            _ => true,
        }));
    }
}
