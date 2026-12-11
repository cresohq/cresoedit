//! Starting a child process from an executable that was written a moment ago.

use std::io;
use std::process::{Child, Command};
use std::time::Duration;

/// Attempts after the first one. The delays double from 1 ms, so the wait is at most ~250 ms.
const BUSY_RETRIES: u32 = 8;

/// Spawns `command`, retrying while the kernel reports the executable as busy (`ETXTBSY`),
/// after stripping `AppImage` runtime variables from its environment.
///
/// Linux refuses to execute a file that any process still has open for writing. Extension
/// binaries are written to a temporary file right before they start. When another thread forks
/// at that moment, its child holds the write handle until it execs, and the spawn fails although
/// this process has closed the file. The handle goes away within milliseconds, so a short retry
/// is enough. Every other error, and the last busy one, is returned as is.
pub(crate) fn spawn_retrying_busy(command: &mut Command) -> io::Result<Child> {
    creso_core::child_env::sanitize(command);
    let mut delay = Duration::from_millis(1);
    for _ in 0..BUSY_RETRIES {
        match command.spawn() {
            Err(error) if error.kind() == io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(delay);
                delay *= 2;
            }
            result => return result,
        }
    }
    command.spawn()
}

#[cfg(all(test, unix))]
mod tests {
    use std::error::Error;
    use std::fs::{self, OpenOptions};
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::Command;
    use std::time::Duration;

    use super::spawn_retrying_busy;

    #[test]
    fn waits_for_a_write_handle_to_close() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let script = dir.path().join("run");
        fs::write(&script, "#!/bin/sh\nexit 0\n")?;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700))?;
        // On Linux the open write handle makes the first attempts fail with `ETXTBSY`.
        let writer = OpenOptions::new().write(true).open(&script)?;
        let closer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            drop(writer);
        });
        let mut child = spawn_retrying_busy(&mut Command::new(&script))?;
        assert!(child.wait()?.success());
        closer.join().map_err(|_| "closer thread panicked")?;
        Ok(())
    }

    #[test]
    fn other_errors_are_returned_at_once() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let missing = dir.path().join("missing");
        let error = spawn_retrying_busy(&mut Command::new(missing))
            .err()
            .ok_or("spawning a missing file must fail")?;
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        Ok(())
    }
}
