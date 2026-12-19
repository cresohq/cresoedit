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
