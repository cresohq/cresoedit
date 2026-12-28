//! Bounded retries for files another program holds for a moment on Windows.
//!
//! A virus scanner or the search index opens freshly written files, and a second CresoEdit saves
//! the same settings. On other systems every operation runs exactly once.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

/// Atomically installs an already synced temporary file, retrying Windows sharing errors.
///
/// # Errors
/// Returns the rename error after retries are exhausted or on a permanent failure.
pub fn persist(temp: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
    // A failed rename returns the temp file, so every attempt renames the same synced copy; if
    // all fail, dropping it removes it and the previous file stays as it was.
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

/// Atomically replaces `path` with `bytes` through a synced temporary file in the same folder,
/// which must exist. On Unix only the user can read the file.
///
/// For files the app owns. [`crate::atomic_write`] is for the user's files: it keeps their
/// permissions, attributes, and links.
///
/// # Errors
/// Returns the first error; the previous file then stays as it was.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // `NamedTempFile` creates the file with mode 0600 on Unix.
    let mut temp = tempfile::NamedTempFile::new_in(parent_dir(path))?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    persist(temp, path)
}

/// Writes `raw` to a new file beside `path` and returns its name: `prefix`, a random part, and
/// `suffix`. Keeps what the user had before a damaged file is replaced; never overwrites an
/// earlier copy.
///
/// # Errors
/// Fails when the copy cannot be created or written.
pub fn keep_copy(path: &Path, prefix: &str, suffix: &str, raw: &[u8]) -> io::Result<PathBuf> {
    let mut copy = tempfile::Builder::new()
        .prefix(prefix)
        .suffix(suffix)
        .tempfile_in(parent_dir(path))?;
    copy.write_all(raw)?;
    copy.as_file().sync_all()?;
    let (_, kept) = copy.keep().map_err(|err| err.error)?;
    tracing::warn!(path = %kept.display(), "Kept a copy of a file that could not be read");
    Ok(kept)
}

/// The folder of `path`; the current one for a bare file name.
#[must_use]
pub fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// Renames a file or folder, retrying Windows sharing errors.
///
/// # Errors
/// Returns the rename error after retries are exhausted or on a permanent failure.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    retry_transient(|| fs::rename(from, to))
}

/// Most attempts of an operation that fails with a transient sharing error.
const MAX_TRANSIENT_ATTEMPTS: u32 = 40;

/// Wait before the second attempt; it doubles up to [`MAX_TRANSIENT_DELAY`] (about 1.5 s in all).
const FIRST_TRANSIENT_DELAY: Duration = Duration::from_millis(2);

/// Longest wait between two attempts.
const MAX_TRANSIENT_DELAY: Duration = Duration::from_millis(50);

/// Retries transient Windows sharing violations with bounded backoff.
///
/// # Errors
/// Returns the last error if the operation does not succeed.
pub fn retry_transient<T>(op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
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

#[cfg(test)]
mod tests;
