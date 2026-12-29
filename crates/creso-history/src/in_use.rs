//! One program at a time records a project: the editor that shows it, or the chat manager while
//! an agent works and no editor does. The log and what is known about the files belong to it.
//!
//! The lock is a file next to the folder of the project, so that clearing the folder keeps it. The
//! system releases it when the program ends, also after a crash.

use std::ffi::OsStr;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::HistoryError;

const EXTENSION: &str = "lock";
/// How long the program that recorded until now may take to finish.
pub(crate) const LIMIT: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_millis(20);

/// The right to record a project.
#[derive(Debug)]
pub(crate) struct InUse {
    _file: File,
}

/// Whether `path` is such a lock instead of the folder of a project.
pub(crate) fn is_lock(path: &Path) -> bool {
    path.extension() == Some(OsStr::new(EXTENSION))
}

impl InUse {
    /// Waits a moment for the program that records into `dir` now. Blocking.
    pub(crate) fn wait(dir: &Path) -> Result<Self, HistoryError> {
        Self::wait_for(dir, LIMIT)
    }

    pub(crate) fn wait_for(dir: &Path, limit: Duration) -> Result<Self, HistoryError> {
        let path: PathBuf = dir.with_extension(EXTENSION);
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)?;
        let until = Instant::now() + limit;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self { _file: file }),
                Err(TryLockError::WouldBlock) if Instant::now() < until => thread::sleep(PAUSE),
                Err(TryLockError::WouldBlock) => return Err(HistoryError::InUse),
                Err(TryLockError::Error(err)) => return Err(err.into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::thread;
    use std::time::Duration;

    use super::InUse;
    use crate::error::HistoryError;

    #[test]
    fn the_second_one_waits_for_the_first() -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let dir = folder.path().join("project");
        let first = InUse::wait(&dir)?;
        let refused = InUse::wait_for(&dir, Duration::from_millis(50));
        assert!(matches!(refused, Err(HistoryError::InUse)));
        thread::scope(|scope| {
            let second = scope.spawn(|| InUse::wait(&dir).is_ok());
            thread::sleep(Duration::from_millis(50));
            assert!(!second.is_finished());
            drop(first);
            assert!(second.join().is_ok_and(|locked| locked));
        });
        Ok(())
    }
}
