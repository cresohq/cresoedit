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

use creso_core::sharing::retry_transient;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use tracing::warn;

use crate::AgentError;

/// Filename prefix of backups written for unusable `agents.json` files.
pub(super) const RECOVERY_PREFIX: &str = "agents-recovery";

/// Reads the config text at `path`.
///
/// Returns `None` when the caller should start from defaults: silently for a missing file, and
/// after backing the file up (with a warning) when it is not valid UTF-8 or cannot be read. The
/// flag tells whether an unusable file is still there but backed up, so a save may replace it.
pub(super) fn read(path: &Path) -> (Option<String>, bool) {
    match retry_transient(|| fs::read(path)) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(raw) => (Some(raw), false),
            Err(err) => {
                warn!(
                    path = %path.display(),
                    error = %err,
                    "agents.json is not valid UTF-8; using defaults"
                );
                (None, back_up(path, err.as_bytes()))
            }
        },
        Err(err) if err.kind() == ErrorKind::NotFound => (None, false),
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
                Err(move_err) => warn!(
                    path = %path.display(),
                    ?move_err,
                    "Failed to move unreadable agents.json aside"
                ),
            }
            (None, false)
        }
    }
}

/// Reads the config text at `path` without writing, backing up, or moving files.
pub(super) fn read_only(path: &Path) -> Option<String> {
    match retry_transient(|| fs::read(path)) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(raw) => Some(raw),
            Err(err) => {
                warn!(
                    path = %path.display(),
                    error = %err,
                    "agents.json is not valid UTF-8; using defaults"
                );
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
            None
        }
    }
}

/// Reads the config text at `path`: `None` when there is no file, an error when it cannot be read.
pub(super) fn read_checked(path: &Path) -> Result<Option<String>, AgentError> {
    match retry_transient(|| fs::read(path)) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|err| std::io::Error::new(ErrorKind::InvalidData, err).into()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

/// [`preserve_unreadable`], logging a failure. Returns whether the backup was written.
pub(super) fn back_up(path: &Path, raw: &[u8]) -> bool {
    preserve_unreadable(path, raw)
        .inspect_err(|backup_err| {
            warn!(
                path = %path.display(),
                ?backup_err,
                "Failed to preserve unreadable agents.json"
            );
        })
        .is_ok()
}

/// Writes `raw` to a new `agents-recovery*.json` file next to `path`.
///
/// # Errors
///
/// Returns [`AgentError::Io`] if the backup cannot be created or written.
fn preserve_unreadable(path: &Path, raw: &[u8]) -> Result<(), AgentError> {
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
    creso_core::sharing::persist(temp, path)?;
    Ok(())
}

fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}
