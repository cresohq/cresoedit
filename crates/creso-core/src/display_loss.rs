//! Remembers across a restart that the app had to close because the display connection ended.

use std::fs;
use std::io;
use std::path::Path;

use tracing::warn;

/// Written when the display connection ended, removed by the next launch.
const DISPLAY_LOST_NAME: &str = "display-lost.log";

/// Notes in the logs folder that the app closes because the display connection ended.
///
/// # Errors
///
/// Returns the error when the note could not be written.
pub fn note_display_lost(reason: &str) -> io::Result<()> {
    note_in(&crate::paths::logs_dir(), reason)
}

/// Whether the last run closed because the display connection ended. Forgets it.
#[must_use]
pub fn take_display_lost() -> bool {
    take_in(&crate::paths::logs_dir())
}

fn note_in(logs_dir: &Path, reason: &str) -> io::Result<()> {
    fs::create_dir_all(logs_dir)?;
    fs::write(logs_dir.join(DISPLAY_LOST_NAME), format!("{reason}\n"))
}

fn take_in(logs_dir: &Path) -> bool {
    match fs::remove_file(logs_dir.join(DISPLAY_LOST_NAME)) {
        Ok(()) => true,
        Err(err) => {
            if err.kind() != io::ErrorKind::NotFound {
                warn!(?err, "Could not remove the note about the lost display");
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{note_in, take_in};

    #[test]
    fn a_lost_display_is_reported_by_one_launch() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let logs = dir.path().join("logs");
        assert!(!take_in(&logs), "nothing happened yet");
        note_in(&logs, "Broken pipe")?;
        note_in(&logs, "Broken pipe")?;
        assert!(take_in(&logs));
        assert!(!take_in(&logs), "told already");
        Ok(())
    }
}
