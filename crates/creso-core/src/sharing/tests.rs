use std::cell::Cell;
use std::io;
use std::time::Duration;

use super::{
    MAX_TRANSIENT_ATTEMPTS, is_windows_sharing_error, keep_copy, rename, replace,
    retry_transient_with,
};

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

#[test]
fn a_folder_is_renamed_and_a_missing_one_reported() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (from, to) = (dir.path().join("neu"), dir.path().join("fertig"));
    std::fs::create_dir(&from)?;
    std::fs::write(from.join("programm"), "x")?;
    rename(&from, &to)?;
    assert_eq!(std::fs::read(to.join("programm"))?, b"x");
    let missing = rename(&from, &to).map_err(|err| err.kind());
    assert_eq!(missing, Err(io::ErrorKind::NotFound));
    Ok(())
}

/// A virus scanner opens freshly written programs: their folder cannot be renamed until it is done.
#[cfg(windows)]
#[test]
fn a_folder_with_a_file_open_for_a_moment_is_renamed() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (from, to) = (dir.path().join("neu"), dir.path().join("fertig"));
    std::fs::create_dir(&from)?;
    std::fs::write(from.join("programm.exe"), "x")?;
    let scan = std::fs::File::open(from.join("programm.exe"))?;
    let done = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        drop(scan);
    });
    let renamed = rename(&from, &to);
    assert!(done.join().is_ok());
    renamed?;
    assert!(to.join("programm.exe").exists());
    Ok(())
}

#[test]
fn replacing_a_file_leaves_no_other_file_and_needs_the_folder() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("state.json");
    replace(&path, b"first, longer")?;
    replace(&path, b"second")?;
    assert_eq!(std::fs::read(&path)?, b"second");
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path)?.permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "only the user can read it");
    }

    let missing = replace(&dir.path().join("gone/state.json"), b"x");
    assert_eq!(
        missing.map_err(|err| err.kind()),
        Err(io::ErrorKind::NotFound)
    );
    assert!(!dir.path().join("gone").exists());
    Ok(())
}

#[test]
fn a_failed_replace_leaves_the_target_and_no_temp_file() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    // A file cannot be renamed over a folder.
    let path = dir.path().join("state.json");
    std::fs::create_dir(&path)?;
    std::fs::write(path.join("keep"), "data")?;
    assert!(replace(&path, b"new").is_err());
    assert_eq!(std::fs::read(path.join("keep"))?, b"data");
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn copies_of_a_damaged_file_keep_every_byte_and_each_other() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("session.toml");
    let first = keep_copy(&path, "recovery-", ".toml", b"\xFF\0one")?;
    let second = keep_copy(&path, "recovery-", ".toml", b"two")?;
    assert_ne!(first, second);
    assert_eq!(std::fs::read(&first)?, b"\xFF\0one");
    assert_eq!(std::fs::read(&second)?, b"two");
    for copy in [&first, &second] {
        assert_eq!(copy.parent(), Some(dir.path()));
        let name = copy.file_name().unwrap_or_default().to_string_lossy();
        assert!(name.starts_with("recovery-"), "{name}");
        assert!(name.ends_with(".toml"), "{name}");
    }
    assert!(!path.exists(), "the file itself is left to the caller");
    Ok(())
}
