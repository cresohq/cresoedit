//! Bounded retries for files another program holds for a moment on Windows.
//!
//! A virus scanner or the search index opens freshly written files, and a second CresoEdit saves
//! the same settings. On other systems every operation runs exactly once.

use std::fs;
use std::io;
use std::path::Path;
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
