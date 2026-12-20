//! Running `gh`, `git` and `ssh` with a time limit and a way to stop them early.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// Output kept from each stream.
const MAX_OUTPUT: u64 = 64 * 1024;
/// How often a running process is checked.
const POLL: Duration = Duration::from_millis(50);
/// How long output is awaited after the process exited. A child it started may keep the pipe
/// open; the output read so far is used then.
const DRAIN: Duration = Duration::from_secs(1);

/// Why a command produced no usable output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunError {
    /// The program could not be started (not installed).
    Missing,
    /// It ran longer than allowed.
    Timeout,
    /// The caller stopped it.
    Cancelled,
    /// It exited with an error; the text is its stderr (or stdout when stderr is empty).
    Failed(String),
}

/// A flag that stops a running command.
#[derive(Debug, Clone, Default)]
pub(crate) struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub(crate) fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Finds `name` in the folders of `PATH`.
pub(crate) fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let binary = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&binary))
        .find(|candidate| candidate.is_file())
}

/// Runs `program` with `args` and returns its stdout.
///
/// # Errors
/// See [`RunError`].
pub(crate) fn run(
    program: &Path,
    args: &[&str],
    timeout: Duration,
    cancel: &Cancel,
) -> Result<String, RunError> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| RunError::Missing)?;
    let stdout = child.stdout.take().map(read_in_background);
    let stderr = child.stderr.take().map(read_in_background);
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) => return Err(RunError::Failed(error.to_string())),
        }
        let stop = if cancel.is_cancelled() {
            Some(RunError::Cancelled)
        } else if started.elapsed() >= timeout {
            Some(RunError::Timeout)
        } else {
            None
        };
        if let Some(error) = stop {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        std::thread::sleep(POLL);
    };
    let collect = |reader: Option<mpsc::Receiver<String>>| {
        reader
            .and_then(|output| output.recv_timeout(DRAIN).ok())
            .unwrap_or_default()
    };
    let out = collect(stdout);
    let err = collect(stderr);
    if status.success() {
        Ok(out)
    } else {
        let message = if err.trim().is_empty() { out } else { err };
        Err(RunError::Failed(
            message
                .trim()
                .lines()
                .take(6)
                .collect::<Vec<_>>()
                .join("\n"),
        ))
    }
}

fn read_in_background(stream: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (sender, output) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut limited = stream.take(MAX_OUTPUT);
        let _ = limited.read_to_end(&mut bytes);
        let _ = sender.send(String::from_utf8_lossy(&bytes).into_owned());
        // Keep draining so the process never blocks on a full pipe.
        let _ = std::io::copy(&mut limited.into_inner(), &mut std::io::sink());
    });
    output
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use super::{Cancel, RunError, run};

    #[cfg(windows)]
    const SHELL: (&str, &str, &str, &str) = (
        "cmd.exe",
        "/C",
        "echo nope >&2 & exit /b 3",
        "for /L %i in (1,1,100000000) do @rem",
    );
    #[cfg(unix)]
    const SHELL: (&str, &str, &str, &str) = ("/bin/sh", "-c", "echo nope >&2; exit 3", "sleep 5");

    #[test]
    fn returns_output_and_errors() {
        let sh = Path::new(SHELL.0);
        let long = Duration::from_secs(10);
        let ok = run(sh, &[SHELL.1, "echo 42"], long, &Cancel::default());
        assert_eq!(ok.as_deref().map(str::trim), Ok("42"));
        let failed = run(sh, &[SHELL.1, SHELL.2], long, &Cancel::default());
        assert_eq!(failed, Err(RunError::Failed("nope".into())));
        let missing = run(Path::new("/nonexistent/x"), &[], long, &Cancel::default());
        assert_eq!(missing, Err(RunError::Missing));
    }

    #[test]
    fn stops_slow_and_cancelled_commands() {
        let sh = Path::new(SHELL.0);
        let slow = run(
            sh,
            &[SHELL.1, SHELL.3],
            Duration::from_millis(100),
            &Cancel::default(),
        );
        assert_eq!(slow, Err(RunError::Timeout));
        let cancel = Cancel::default();
        cancel.cancel();
        let stopped = run(sh, &[SHELL.1, SHELL.3], Duration::from_secs(10), &cancel);
        assert_eq!(stopped, Err(RunError::Cancelled));
    }
}
