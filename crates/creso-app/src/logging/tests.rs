use std::error::Error;
use std::fs;

use super::{APP_LOG_NAME, MAX_LOG_FILES, build_file_appender};

fn daily_log_count(dir: &std::path::Path) -> Result<usize, Box<dyn Error>> {
    let mut count = 0;
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        if name.to_string_lossy().starts_with(APP_LOG_NAME) {
            count += 1;
        }
    }
    Ok(count)
}

#[test]
fn creates_log_file_in_writable_dir() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let _appender = build_file_appender(dir.path())?;
    assert_eq!(daily_log_count(dir.path())?, 1);
    Ok(())
}

#[test]
fn returns_error_instead_of_panicking_when_dir_is_a_file() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let not_a_dir = dir.path().join("logs");
    fs::write(&not_a_dir, b"")?;
    assert!(build_file_appender(&not_a_dir).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn returns_error_instead_of_panicking_for_read_only_dir() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir()?;
    let logs = dir.path().join("logs");
    fs::create_dir(&logs)?;
    fs::set_permissions(&logs, fs::Permissions::from_mode(0o555))?;
    // Root ignores directory permissions; the check is meaningless there.
    let writable = fs::write(logs.join("probe"), b"").is_ok();
    let result = build_file_appender(&logs);
    fs::set_permissions(&logs, fs::Permissions::from_mode(0o755))?;
    if !writable {
        assert!(result.is_err());
    }
    Ok(())
}

#[test]
fn prunes_old_daily_logs() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    for day in 1..=20 {
        fs::write(
            dir.path().join(format!("{APP_LOG_NAME}.2020-01-{day:02}")),
            b"old",
        )?;
    }
    fs::write(dir.path().join("crash-pending.log"), b"keep")?;
    let _appender = build_file_appender(dir.path())?;
    assert_eq!(daily_log_count(dir.path())?, MAX_LOG_FILES);
    assert!(dir.path().join("crash-pending.log").is_file());
    Ok(())
}
