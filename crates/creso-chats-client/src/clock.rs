//! One moment, for durations and on the wall clock.

use std::time::{Instant, SystemTime};

/// One moment, for durations and on the wall clock.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    pub now: Instant,
    pub time: SystemTime,
}

impl Clock {
    /// The clock of this computer.
    #[must_use]
    pub fn system() -> Self {
        Self {
            now: Instant::now(),
            time: SystemTime::now(),
        }
    }
}
