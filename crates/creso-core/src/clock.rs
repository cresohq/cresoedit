//! The current time as a Unix timestamp. A clock set before 1970 counts as 1970.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn since_epoch() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

/// `time` as seconds since the Unix epoch.
#[must_use]
pub fn unix_seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Seconds since the Unix epoch.
#[must_use]
pub fn unix_secs() -> u64 {
    since_epoch().as_secs()
}

/// [`unix_secs`] for calculations with times in the past and signed timestamps.
#[must_use]
pub fn unix_secs_signed() -> i64 {
    i64::try_from(unix_secs()).unwrap_or(i64::MAX)
}

/// Milliseconds since the Unix epoch.
#[must_use]
pub fn unix_millis() -> u64 {
    u64::try_from(since_epoch().as_millis()).unwrap_or(u64::MAX)
}

/// Nanoseconds since the Unix epoch, for names that no earlier call used.
#[must_use]
pub fn unix_nanos() -> u128 {
    since_epoch().as_nanos()
}
