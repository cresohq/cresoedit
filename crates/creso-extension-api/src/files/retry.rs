//! Bounded retries for files another program holds for a moment on Windows.

use std::io;
use std::thread;
use std::time::Duration;

/// Most attempts of an operation that fails with a transient sharing error.
const MAX_TRANSIENT_ATTEMPTS: u32 = 40;

/// Wait before the second attempt; it doubles up to [`MAX_TRANSIENT_DELAY`] (about 1.5 s in all).
const FIRST_TRANSIENT_DELAY: Duration = Duration::from_millis(2);

/// Longest wait between two attempts.
const MAX_TRANSIENT_DELAY: Duration = Duration::from_millis(50);

/// Runs `op` again while Windows refuses it because another program holds the file.
///
/// It gives up after about 1.5 seconds. A virus scanner or the search index opens freshly written files for a moment. On
/// other systems `op` runs exactly once.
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
mod tests {
    use std::cell::Cell;
    use std::io;
    use std::time::Duration;

    use super::{MAX_TRANSIENT_ATTEMPTS, is_windows_sharing_error, retry_transient_with};

    fn access_denied() -> io::Error {
        io::Error::from_raw_os_error(5)
    }

    #[test]
    fn recognizes_the_windows_sharing_errors_only() {
        for code in [5, 32, 33] {
            assert!(is_windows_sharing_error(&io::Error::from_raw_os_error(
                code
            )));
        }
        assert!(!is_windows_sharing_error(&io::Error::from_raw_os_error(2)));
        assert!(!is_windows_sharing_error(&io::Error::other("other")));
    }

    #[test]
    fn retries_a_transient_error_until_it_clears() -> io::Result<()> {
        let calls = Cell::new(0);
        let mut waits = Vec::new();
        let value = retry_transient_with(
            || {
                calls.set(calls.get() + 1);
                if calls.get() < 4 {
                    Err(access_denied())
                } else {
                    Ok("saved")
                }
            },
            is_windows_sharing_error,
            |delay| waits.push(delay),
        )?;
        assert_eq!(value, "saved");
        assert_eq!(calls.get(), 4);
        assert_eq!(
            waits,
            [2, 4, 8].map(Duration::from_millis),
            "waits double between attempts"
        );
        Ok(())
    }

    #[test]
    fn gives_up_after_the_attempt_limit_with_bounded_waits() {
        let calls = Cell::new(0);
        let mut total = Duration::ZERO;
        let result: io::Result<()> = retry_transient_with(
            || {
                calls.set(calls.get() + 1);
                Err(access_denied())
            },
            is_windows_sharing_error,
            |delay| total += delay,
        );
        assert_eq!(
            result.map_err(|err| err.raw_os_error()),
            Err(Some(5)),
            "the last error is returned"
        );
        assert_eq!(calls.get(), MAX_TRANSIENT_ATTEMPTS);
        assert!(total < Duration::from_secs(3), "waited {total:?}");
    }

    #[test]
    fn other_errors_fail_at_once_without_waiting() {
        let calls = Cell::new(0);
        let waits = Cell::new(0);
        let result: io::Result<()> = retry_transient_with(
            || {
                calls.set(calls.get() + 1);
                Err(io::Error::from(io::ErrorKind::NotFound))
            },
            is_windows_sharing_error,
            |_| waits.set(waits.get() + 1),
        );
        assert!(result.is_err());
        assert_eq!((calls.get(), waits.get()), (1, 0));
    }
}
