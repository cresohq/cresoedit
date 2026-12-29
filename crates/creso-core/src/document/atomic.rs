//! Crash-safe saving with [`CoreError`]s. The save itself is
//! [`creso_extension_api::files`]: extensions write the user's files the same way.

use std::fs::File;
use std::io::{self, BufWriter};
use std::path::Path;

use creso_extension_api::files::{self, SaveError};
pub use creso_extension_api::files::{ATOMIC_SAVE_TEMP_MARKER, ReadOnlyPolicy};

use crate::CoreError;

impl From<SaveError> for CoreError {
    fn from(error: SaveError) -> Self {
        match error {
            SaveError::Io(error) => Self::Io(error),
            SaveError::ReadOnly { path, .. } => Self::ReadOnly { path },
            SaveError::Locked { path, .. } => Self::Locked { path },
            SaveError::DanglingSymlink { link, source, .. } => {
                Self::DanglingSymlink { link, source }
            }
            other => Self::Io(io::Error::other(other)),
        }
    }
}

/// [`files::atomic_write`].
///
/// # Errors
///
/// As [`atomic_write_with_policy`].
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    Ok(files::atomic_write(path, bytes)?)
}

/// [`files::atomic_write_with`].
///
/// # Errors
///
/// As [`atomic_write_with_policy`].
pub fn atomic_write_with(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> Result<(), CoreError> {
    Ok(files::atomic_write_with(path, write)?)
}

/// [`files::atomic_write_with_policy`].
///
/// # Errors
///
/// Returns [`CoreError::ReadOnly`] if the existing file is not writable and `policy` is
/// [`ReadOnlyPolicy::Refuse`], [`CoreError::Locked`] if it is locked against any change,
/// [`CoreError::DanglingSymlink`] if `path` is a symlink whose target does not exist (nothing is
/// written in these cases), or [`CoreError::Io`] if any filesystem operation (or `write`) fails.
pub fn atomic_write_with_policy(
    path: &Path,
    policy: ReadOnlyPolicy,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> Result<(), CoreError> {
    Ok(files::atomic_write_with_policy(path, policy, write)?)
}

/// [`files::atomic_create_with`].
///
/// # Errors
///
/// Returns [`CoreError::Io`] with [`io::ErrorKind::AlreadyExists`] if anything exists at `path`
/// (nothing is written then), or if any other filesystem operation (or `write`) fails.
pub fn atomic_create_with(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> Result<(), CoreError> {
    Ok(files::atomic_create_with(path, write)?)
}
