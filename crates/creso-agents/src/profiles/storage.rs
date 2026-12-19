//! Reading and writing `agents.json` without losing the user's file.
//!
//! Only a missing file is silently treated as "no settings yet". A file that exists but cannot be
//! used is kept as an `agents-recovery*.json` backup next to it before defaults take over, so the
//! next save never overwrites the user's profiles. Saves go through a unique, synced temp file so
//! concurrent writers never rename a mixed file into place.
//!
//! Windows refuses to open or replace a file for a moment while another writer replaces it
//! ("Access is denied" or a sharing violation). Reads and the final rename retry those errors
//! briefly, so a save racing another one neither fails nor makes a reader take the settings for
//! unreadable and fall back to defaults.

use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use tracing::warn;

use crate::AgentError;

/// Filename prefix of backups written for unusable `agents.json` files.
pub(super) const RECOVERY_PREFIX: &str = "agents-recovery";

/// Reads the config text at `path`.
///
/// Returns `None` when the caller should start from defaults: silently for a missing file, and
/// after backing the file up (with a warning) when it is not valid UTF-8 or cannot be read.
pub(super) fn read(path: &Path) -> Option<String> {
    match retry_transient(|| fs::read(path)) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(raw) => Some(raw),
            Err(err) => {
                warn!(
                    path = %path.display(),
                    error = %err,
                    "agents.json is not valid UTF-8; using defaults"
                );
                if let Err(backup_err) = preserve_unreadable(path, err.as_bytes()) {
                    warn!(
                        path = %path.display(),
                        ?backup_err,
                        "Failed to preserve unreadable agents.json"
                    );
                }
                None
            }
        },
        Err(err) if err.kind() == ErrorKind::NotFound => None,
        Err(err) => {
            warn!(
                path = %path.display(),
                error = %err,
                "Failed to read agents.json; using defaults"
            );
            match move_aside(path) {
                Ok(backup) => {
                    warn!(path = %backup.display(), "Moved unreadable agents.json aside");
                }
                Err(move_err) => {
                    warn!(
                        path = %path.display(),
                        ?move_err,
                        "Failed to move unreadable agents.json aside"
                    );
                }
            }
            None
        }
    }
}

/// Writes `raw` to a new `agents-recovery*.json` file next to `path`.
///
/// # Errors
///
/// Returns [`AgentError::Io`] if the backup cannot be created or written.
pub(super) fn preserve_unreadable(path: &Path, raw: &[u8]) -> Result<(), AgentError> {
    let mut backup = tempfile::Builder::new()
        .prefix(RECOVERY_PREFIX)
        .suffix(".json")
        .tempfile_in(parent_dir(path))?;
    backup.write_all(raw)?;
    backup.as_file().sync_all()?;
    let (_, backup_path) = backup.keep().map_err(|err| err.error)?;
    warn!(path = %backup_path.display(), "Preserved unreadable agents.json");
    Ok(())
}

/// Renames a file that cannot be read to a new `agents-recovery*.json` name next to it.
///
/// Renaming needs no read access, so the user's bytes survive even when only the directory is
/// writable.
fn move_aside(path: &Path) -> Result<PathBuf, AgentError> {
    let placeholder = tempfile::Builder::new()
        .prefix(RECOVERY_PREFIX)
        .suffix(".json")
        .tempfile_in(parent_dir(path))?
        .into_temp_path();
    // On failure `placeholder` is dropped and removes the empty file again.
    fs::rename(path, &placeholder)?;
    placeholder
        .keep()
        .map_err(|err| AgentError::from(err.error))
}

/// Replaces `path` with `contents` through a unique temp file in the same directory.
///
/// # Errors
///
/// Returns [`AgentError::Io`] if the directory, the temp file, or the final rename fails.
pub(super) fn write_atomically(path: &Path, contents: &[u8]) -> Result<(), AgentError> {
    let parent = parent_dir(path);
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(contents)?;
    temp.as_file().sync_all()?;
    // A failed rename returns the temp file, so every attempt renames the same synced copy; if
    // all fail, dropping it removes it and the previous `agents.json` stays as it was.
    let mut pending = Some(temp);
    retry_transient(|| {
        let temp = pending
            .take()
            .ok_or_else(|| io::Error::other("temp file already persisted"))?;
        temp.persist(path).map(drop).map_err(|err| {
            let tempfile::PersistError { error, file } = err;
            pending = Some(file);
            error
        })
    })?;
    Ok(())
}

/// Most attempts of an operation that fails with a transient sharing error.
const MAX_TRANSIENT_ATTEMPTS: u32 = 40;

/// Wait before the second attempt; it doubles up to [`MAX_TRANSIENT_DELAY`] (about 1.5 s in all).
const FIRST_TRANSIENT_DELAY: Duration = Duration::from_millis(2);

/// Longest wait between two attempts.
const MAX_TRANSIENT_DELAY: Duration = Duration::from_millis(50);

/// Runs `op` again while it fails with an error [`is_transient`] accepts.
fn retry_transient<T>(op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    retry_transient_with(op, is_transient, thread::sleep)
}

/// Core of [`retry_transient`] with the error check and the wait passed in, for tests.
fn retry_transient_with<T>(
    mut op: impl FnMut() -> io::Result<T>,
    transient: impl Fn(&io::Error) -> bool,
    mut wait: impl FnMut(Duration),
) -> io::Result<T> {
    let mut delay = FIRST_TRANSIENT_DELAY;
    let mut attempt = 1;
    loop {
        match op() {
            Err(err) if attempt < MAX_TRANSIENT_ATTEMPTS && transient(&err) => {
                wait(delay);
                delay = (delay * 2).min(MAX_TRANSIENT_DELAY);
                attempt += 1;
            }
            result => return result,
        }
    }
}

/// Whether `err` is Windows refusing access while another process replaces the file.
fn is_transient(err: &io::Error) -> bool {
    cfg!(windows) && is_windows_sharing_error(err)
}

/// `ERROR_ACCESS_DENIED`, `ERROR_SHARING_VIOLATION`, and `ERROR_LOCK_VIOLATION`.
fn is_windows_sharing_error(err: &io::Error) -> bool {
    matches!(err.raw_os_error(), Some(5 | 32 | 33))
}

fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

#[cfg(test)]
mod tests;
