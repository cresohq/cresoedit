//! When the last automatic check ran, so that it happens at most once a day across restarts.

use std::fs;
use std::io;
use std::path::Path;

/// Seconds between two automatic checks.
pub const CHECK_INTERVAL_SECONDS: u64 = 24 * 60 * 60;

/// Seconds until the next automatic check is due; `0` when it is due now.
///
/// `last_check` and `now` are Unix times in seconds. A `last_check` in the future (the clock was
/// set back) counts as a check that just ran.
#[must_use]
pub const fn seconds_until_due(last_check: Option<u64>, now: u64) -> u64 {
    match last_check {
        None => 0,
        Some(last) if last > now => CHECK_INTERVAL_SECONDS,
        Some(last) => CHECK_INTERVAL_SECONDS.saturating_sub(now - last),
    }
}

/// Reads the Unix time of the last check from `path`. `None` when no check was recorded.
#[must_use]
pub fn read_last_check(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Records `now` as the time of the last check in `path`.
///
/// # Errors
/// When the file or its folder cannot be written.
pub fn write_last_check(path: &Path, now: u64) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, now.to_string())
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;

    #[test]
    fn a_check_is_due_once_a_day() {
        let day = CHECK_INTERVAL_SECONDS;
        assert_eq!(seconds_until_due(None, 1_000), 0);
        assert_eq!(seconds_until_due(Some(1_000), 1_000), day);
        assert_eq!(seconds_until_due(Some(1_000), 1_000 + 3_600), day - 3_600);
        assert_eq!(seconds_until_due(Some(1_000), 1_000 + day), 0);
        assert_eq!(seconds_until_due(Some(1_000), 1_000 + 3 * day), 0);
        // The clock went back: wait a full day instead of checking in a loop.
        assert_eq!(seconds_until_due(Some(5_000), 1_000), day);
    }

    #[test]
    fn the_last_check_survives_a_restart() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("state/last-update-check");
        assert_eq!(read_last_check(&path), None);
        write_last_check(&path, 1_765_000_000)?;
        assert_eq!(read_last_check(&path), Some(1_765_000_000));
        std::fs::write(&path, "not a number")?;
        assert_eq!(read_last_check(&path), None);
        Ok(())
    }
}
