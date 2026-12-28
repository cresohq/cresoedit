//! Lets only one program at a time change a settings file.
//!
//! CresoEdit and `cresocli` share `config.toml` and `agents.json`. Each reads the file, merges
//! its own change in, and writes it again; the lock covers these three steps, so neither writes
//! over a change the other made in between. The system releases it when its holder ends, so a
//! crash leaves nothing locked.

use std::fs::{self, File, TryLockError};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use tracing::warn;

/// Name of the empty lock file in the settings folder.
const LOCK_FILE: &str = ".settings.lock";
/// The lock is held for milliseconds. After this time its holder is stuck (stopped with Ctrl+Z,
/// for example), and saving without the lock is better than not saving.
const LOCK_TIMEOUT: Duration = Duration::from_secs(3);
const RETRY_DELAY: Duration = Duration::from_millis(10);

/// Runs `change`, which reads and writes the settings file at `path`, while no other program
/// changes a file in the same folder (blocking I/O). Not reentrant.
///
/// Where the lock cannot be taken (a file system without locks, a read-only folder), `change`
/// runs without it and reports its own errors.
pub fn with_settings_lock<T>(path: &Path, change: impl FnOnce() -> T) -> T {
    with_timeout(path, LOCK_TIMEOUT, change)
}

fn with_timeout<T>(path: &Path, timeout: Duration, change: impl FnOnce() -> T) -> T {
    // Closing the file at the end of this function releases the lock.
    let _lock = acquire(path, timeout);
    change()
}

fn acquire(path: &Path, timeout: Duration) -> Option<File> {
    let folder = path.parent()?;
    fs::create_dir_all(folder).ok()?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join(LOCK_FILE))
        .ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                thread::sleep(RETRY_DELAY);
            }
            Err(err) => {
                warn!(folder = %folder.display(), %err, "Saving settings without the lock");
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::sync::Arc;

    use super::*;

    #[test]
    fn changes_of_several_writers_all_arrive() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let path = Arc::new(dir.path().join("new-folder/counter"));
        let writers: Vec<_> = (0..4)
            .map(|_| {
                let path = Arc::clone(&path);
                thread::spawn(move || {
                    for _ in 0..25 {
                        with_settings_lock(&path, || {
                            let old = fs::read_to_string(&*path).unwrap_or_default();
                            let count: u32 = old.parse().unwrap_or_default();
                            let _ = fs::write(&*path, (count + 1).to_string());
                        });
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().map_err(|_| "a writer panicked")?;
        }
        assert_eq!(fs::read_to_string(&*path)?, "100");
        Ok(())
    }

    #[test]
    fn a_stuck_holder_does_not_block_forever() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.toml");
        let _held = acquire(&path, Duration::ZERO).ok_or("no lock")?;
        assert_eq!(with_timeout(&path, Duration::from_millis(20), || 7), 7);
        Ok(())
    }
}
