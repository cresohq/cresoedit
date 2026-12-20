//! Starting and ending extension processes.
//!
//! Every extension process starts in its own process group (Unix). Ending it also ends the
//! helpers it started (`gh`, `ssh`, …), so none of them keeps running after the extension, and
//! none keeps a pipe of the extension open. Windows has no process groups: there the helpers are
//! ended with the extension's process tree while the extension still runs.

use std::io;
use std::process::{Child, Command, ExitStatus};
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

/// `CREATE_NO_WINDOW`: extension processes talk through pipes, so they get no console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Attempts after the first one. The delays double from 1 ms, so the wait is at most ~250 ms.
const BUSY_RETRIES: u32 = 8;

/// Spawns `command`, retrying while the kernel reports the executable as busy (`ETXTBSY`),
/// after stripping `AppImage` runtime variables from its environment.
///
/// Linux refuses to execute a file that any process still has open for writing. Extension
/// binaries are written to a file right before they start. When another thread forks
/// at that moment, its child holds the write handle until it execs, and the spawn fails although
/// this process has closed the file. The handle goes away within milliseconds, so a short retry
/// is enough. Every other error, and the last busy one, is returned as is.
///
/// The child leads a new process group (Unix), see [`kill_group`].
pub(crate) fn spawn_retrying_busy(command: &mut Command) -> io::Result<Child> {
    creso_core::child_env::sanitize(command);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, CREATE_NO_WINDOW);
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

/// Longest pause between two checks while waiting for an exit.
#[cfg(unix)]
const POLL_MAX: Duration = Duration::from_millis(8);

/// Waits up to `timeout` for `child` to exit on its own. When it does, kills the helpers it
/// left in its process group and reaps it. `Ok(None)` while it still runs; nothing is killed
/// then.
///
/// # Errors
/// Fails when the exit status cannot be read.
pub(crate) fn wait_exit(child: &mut Child, timeout: Duration) -> io::Result<Option<ExitStatus>> {
    #[cfg(unix)]
    {
        // Polls without reaping, so the group is signaled while its id cannot be reused yet.
        let deadline = Instant::now() + timeout;
        let mut pause = Duration::from_millis(1);
        loop {
            match group::exited(child) {
                Some(true) => {
                    group::kill(child);
                    return child.wait().map(Some);
                }
                // Already reaped (by an earlier wait): only the cached status is left.
                None => return child.try_wait(),
                Some(false) => {}
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(None);
            }
            std::thread::sleep(pause.min(deadline - now));
            pause = (pause * 2).min(POLL_MAX);
        }
    }
    #[cfg(not(unix))]
    {
        wait_timeout::ChildExt::wait_timeout(child, timeout)
    }
}

/// Kills `child` and every process in its group without waiting.
pub(crate) fn kill_group(child: &mut Child) {
    #[cfg(unix)]
    group::kill(child);
    #[cfg(windows)]
    tree::kill(child);
    let _ = child.kill();
}

/// Waits up to `grace` for `child` to exit (when `graceful`), then kills it with its group and
/// reaps it.
pub(crate) fn end(mut child: Child, grace: Duration, graceful: bool) {
    if graceful && matches!(wait_exit(&mut child, grace), Ok(Some(_))) {
        return;
    }
    kill_group(&mut child);
    let _ = child.wait();
}

#[cfg(unix)]
mod group {
    use std::process::Child;

    use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};

    /// Whether `child` has exited: `Some(false)` while it runs, `None` once it was reaped (its
    /// pid and group may belong to another process by now).
    pub(super) fn exited(child: &Child) -> Option<bool> {
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG;
        waitid(WaitId::Pid(Pid::from_child(child)), options)
            .ok()
            .map(|status| status.is_some())
    }

    /// Sends `SIGKILL` to the group `child` leads, unless `child` was reaped already.
    pub(super) fn kill(child: &Child) {
        if exited(child).is_some() {
            let _ = kill_process_group(Pid::from_child(child), Signal::KILL);
        }
    }
}

#[cfg(windows)]
mod tree {
    use std::os::windows::process::CommandExt as _;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};

    use super::CREATE_NO_WINDOW;

    /// `taskkill.exe` of this Windows installation, never one found on `PATH`.
    fn taskkill() -> Option<PathBuf> {
        let root = std::env::var_os("SystemRoot")?;
        Some(Path::new(&root).join("System32").join("taskkill.exe"))
    }

    /// Ends `child` and the processes it started (`taskkill /T`) while `child` still runs. The
    /// open handle in `child` keeps its process id from being reused. Once `child` has exited,
    /// Windows no longer finds its helpers through it, so nothing is done then.
    pub(super) fn kill(child: &mut Child) {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        let Some(taskkill) = taskkill() else {
            return;
        };
        let ended = Command::new(taskkill)
            .args(["/T", "/F", "/PID"])
            .arg(child.id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        if let Err(error) = ended {
            tracing::debug!(%error, "could not end the extension's process tree");
        }
    }
}

#[cfg(all(test, windows))]
mod windows_tests;

#[cfg(all(test, unix))]
mod tests {
    use std::error::Error;
    use std::fs::{self, OpenOptions};
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::{Child, Command};
    use std::time::Duration;

    use super::{end, spawn_retrying_busy, wait_exit};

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

    /// Starts a script that runs `sleep` in the background, writes its pid, and then `rest`.
    fn with_helper(dir: &std::path::Path, rest: &str) -> Result<(Child, i32), Box<dyn Error>> {
        let script = dir.join("run");
        let pid_file = dir.join("pid");
        let body = format!(
            "#!/bin/sh\nsleep 30 &\necho $! > '{}'\n{rest}\n",
            pid_file.display()
        );
        fs::write(&script, body)?;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700))?;
        let mut child = spawn_retrying_busy(&mut Command::new(&script))?;
        // macOS starts `/bin/sh` slowly while many tests run at once; allow 15 s.
        for _ in 0..1500 {
            if let Some(pid) = fs::read_to_string(&pid_file)
                .ok()
                .and_then(|text| text.trim().parse().ok())
            {
                return Ok((child, pid));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err(format!(
            "the script never wrote the helper's pid: {:?}",
            child.try_wait()
        )
        .into())
    }

    /// Whether `pid` disappears (is killed and reaped by its new parent) within ten seconds.
    fn disappears(pid: i32) -> bool {
        let pid = rustix::process::Pid::from_raw(pid);
        (0..1000).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            pid.is_none_or(|pid| rustix::process::test_kill_process(pid).is_err())
        })
    }

    #[test]
    fn helpers_left_by_an_exited_process_are_ended() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let (mut child, helper) = with_helper(dir.path(), "exit 0")?;
        let status = wait_exit(&mut child, Duration::from_secs(5))?.ok_or("did not exit")?;
        assert!(status.success());
        assert!(
            disappears(helper),
            "the background helper must not outlive the extension"
        );
        Ok(())
    }

    #[test]
    fn killing_a_running_process_ends_its_helpers() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let (child, helper) = with_helper(dir.path(), "wait")?;
        end(child, Duration::ZERO, false);
        assert!(disappears(helper));
        Ok(())
    }
}
