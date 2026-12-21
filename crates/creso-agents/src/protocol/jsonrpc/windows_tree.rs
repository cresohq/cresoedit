//! Ending an agent together with the processes it started (Windows has no process groups).

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// `CREATE_NO_WINDOW`.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `taskkill.exe` of this Windows installation, never one found on `PATH`.
fn taskkill() -> Option<PathBuf> {
    let root = std::env::var_os("SystemRoot")?;
    Some(Path::new(&root).join("System32").join("taskkill.exe"))
}

/// Ends `child` and every process it started (`taskkill /T /F`) while `child` still runs: the
/// open handle in `child` keeps its process id from being reused. Once `child` has exited,
/// Windows no longer finds its helpers through it, so nothing is done then. Waits for
/// `taskkill`, which takes a few milliseconds. Whether it worked or not, the caller still kills
/// `child` itself afterwards.
pub(super) fn end(child: &mut Child) {
    if !matches!(child.try_wait(), Ok(None)) {
        return;
    }
    if let Err(error) = kill_tree(child.id()) {
        tracing::warn!(%error, "could not end the agent's helper processes");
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
    use std::error::Error;
    use std::os::windows::process::CommandExt as _;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    /// A failed `taskkill` is an error, not silently ignored.
    #[test]
    fn a_tree_that_cannot_be_ended_is_reported() {
        // Process ids are multiples of four: 3 never names a process.
        assert!(super::kill_tree(3).is_err());
    }

    /// A helper the agent started (here `ping`, holding its output file open) ends with it.
    #[test]
    fn ending_an_agent_ends_the_programs_it_started() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let output = dir.path().join("helper output.txt");
        let line = format!(
            "/d /s /c \"ping -n 60 127.0.0.1 > \"{}\"\"",
            output.display()
        );
        let mut agent = Command::new("cmd.exe")
            .raw_arg(line)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let start = Instant::now();
        while !output.exists() && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(output.exists(), "the helper did not start");
        // `ping` runs as a child of `cmd`: give it a moment to have started.
        std::thread::sleep(Duration::from_millis(500));
        super::super::kill_process_tree(&mut agent);
        let _ = agent.wait();
        // Only a running helper still holds the file open.
        let start = Instant::now();
        let mut removed = std::fs::remove_file(&output);
        while removed.is_err() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
            removed = std::fs::remove_file(&output);
        }
        assert!(removed.is_ok(), "the helper still runs: {removed:?}");
        Ok(())
    }
}
