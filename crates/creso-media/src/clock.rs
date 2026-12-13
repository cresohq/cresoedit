//! The wall clock that times playback when there is no sound to follow.

use std::time::{Duration, Instant};

/// A stopwatch that starts at a playback position and can be paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaybackClock {
    base: Duration,
    running_since: Option<Instant>,
}

impl PlaybackClock {
    /// A stopped clock showing `position`.
    pub const fn paused_at(position: Duration) -> Self {
        Self {
            base: position,
            running_since: None,
        }
    }

    /// The playback position at `now`.
    pub fn position(&self, now: Instant) -> Duration {
        self.running_since.map_or(self.base, |since| {
            self.base + now.saturating_duration_since(since)
        })
    }

    /// Returns `true` while the clock runs.
    pub const fn is_running(&self) -> bool {
        self.running_since.is_some()
    }

    /// Starts the clock at `now`; does nothing while it runs.
    pub const fn play(&mut self, now: Instant) {
        if self.running_since.is_none() {
            self.running_since = Some(now);
        }
    }

    /// Stops the clock at `now`, keeping the position it reached.
    pub fn pause(&mut self, now: Instant) {
        self.base = self.position(now);
        self.running_since = None;
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::PlaybackClock;

    #[test]
    fn runs_pauses_and_resumes() {
        let t0 = Instant::now();
        let secs = Duration::from_secs;
        let mut clock = PlaybackClock::paused_at(secs(10));
        assert_eq!(clock.position(t0 + secs(5)), secs(10));
        clock.play(t0);
        clock.play(t0 + secs(1));
        assert!(clock.is_running());
        assert_eq!(clock.position(t0 + secs(2)), secs(12));
        clock.pause(t0 + secs(3));
        assert!(!clock.is_running());
        assert_eq!(clock.position(t0 + secs(60)), secs(13));
        clock.play(t0 + secs(60));
        assert_eq!(clock.position(t0 + secs(61)), secs(14));
        // A `now` before the start never moves the clock backwards.
        assert_eq!(clock.position(t0), secs(13));
    }
}
