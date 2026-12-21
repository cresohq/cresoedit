//! Ending a process together with the processes it started on Windows, which has no process
//! groups.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::child_env::CREATE_NO_WINDOW;

/// `taskkill.exe` of this Windows installation, never one found on `PATH`.
fn taskkill() -> Option<PathBuf> {
    let root = std::env::var_os("SystemRoot")?;
    Some(Path::new(&root).join("System32").join("taskkill.exe"))
}

/// Ends `child` and every process it started, while `child` still runs.
///
/// The open handle in `child` keeps its process id from being reused for `taskkill /T /F`. Once
/// `child` has exited, Windows no longer finds its helpers through it, so nothing is done then.
///
/// Blocking: waits for `taskkill`, which takes a few milliseconds. Whether it worked or not, the
/// caller still kills `child` itself afterwards.
pub fn end(child: &mut Child) {
    if !matches!(child.try_wait(), Ok(None)) {
        return;
    }
    if let Err(error) = kill_tree(child.id()) {
        tracing::warn!(%error, "could not end the helper processes of a stopped program");
    }
}

/// Runs `taskkill /T /F` for `pid`. Fails when `taskkill` cannot run or reports an error (its
/// exit code: for example 128 when the process is gone, 1 when access was denied).
fn kill_tree(pid: u32) -> io::Result<()> {
    use std::os::windows::process::CommandExt as _;
    let taskkill = taskkill()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "SystemRoot is not set"))?;
    let status = Command::new(taskkill)
        .args(["/T", "/F", "/PID"])
        .arg(pid.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("taskkill ended with {status}")))
    }
}

#[cfg(test)]
mod tests {
    /// A failed `taskkill` is an error, not silently ignored.
    #[test]
    fn a_tree_that_cannot_be_ended_is_reported() {
        // Process ids are multiples of four: 3 never names a process.
        assert!(super::kill_tree(3).is_err());
    }
}
