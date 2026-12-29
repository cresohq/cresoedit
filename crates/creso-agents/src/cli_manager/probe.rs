//! Short CLI probes (`--version`, `status`, `models`) with a timeout.
//!
//! stdout and stderr are drained on their own threads while the probe runs. Reading them only
//! after the exit would let a probe that prints more than the pipe buffer (about 64 KiB) block in
//! `write`, never exit, and be killed as "Timed out".

use std::io::{ErrorKind, Read};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use tracing::{debug, warn};
use wait_timeout::ChildExt as _;

use super::{PROBE_TIMEOUT, build_cli_command};

/// How long to keep reading output after the probe exited.
///
/// The pipes close right at the exit unless a background child of the probe inherited them; this
/// bounds the wait for such a child instead of hanging on it.
const DRAIN_GRACE: Duration = Duration::from_secs(2);

/// Size of one read from a probe's pipe.
const READ_CHUNK: usize = 16 * 1024;

pub(super) fn run_probe_command(
    binary: &Path,
    args: &[&str],
    env_overrides: &[(String, String)],
) -> Result<String, String> {
    run_probe_with_exit(binary, args, env_overrides, None)
}

pub(super) fn run_probe_with_exit(
    binary: &Path,
    args: &[&str],
    env_overrides: &[(String, String)],
    accepted_exit: Option<i32>,
) -> Result<String, String> {
    run_probe_with_timeout(binary, args, env_overrides, accepted_exit, PROBE_TIMEOUT)
}

fn run_probe_with_timeout(
    binary: &Path,
    args: &[&str],
    env_overrides: &[(String, String)],
    accepted_exit: Option<i32>,
    timeout: Duration,
) -> Result<String, String> {
    let mut cmd = build_cli_command(binary, args, false, env_overrides);

    let mut child = crate::kept::spawn(&mut cmd)
        .map_err(|err| format!("failed to launch {}: {err}", binary.display()))?;
    let stdout = child.stdout.take().map(PipeDrain::start);
    let stderr = child.stderr.take().map(PipeDrain::start);

    let status = match child.wait_timeout(timeout) {
        Ok(Some(status)) => status,
        Ok(None) => {
            let _ = child.kill();
            let _ = child.wait();
            warn!(binary = %binary.display(), "CLI probe timed out");
            return Err(String::from("Timed out"));
        }
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("probe error: {err}"));
        }
    };

    let deadline = Instant::now() + DRAIN_GRACE;
    let stdout = stdout.map_or_default(|pipe| pipe.collect(deadline));
    let stderr = stderr.map_or_default(|pipe| pipe.collect(deadline));
    if status.success() || accepted_exit.is_some_and(|code| status.code() == Some(code)) {
        Ok(if stdout.trim().is_empty() {
            stderr
        } else {
            stdout
        })
    } else {
        let err_line = stderr
            .lines()
            .chain(stdout.lines())
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("non-zero exit");
        debug!(binary = %binary.display(), args = ?args, err = err_line, "CLI probe failed");
        Err(err_line.to_owned())
    }
}

/// Reads one pipe of a running probe on a background thread.
struct PipeDrain {
    chunks: Receiver<Vec<u8>>,
}

impl PipeDrain {
    fn start(mut pipe: impl Read + Send + 'static) -> Self {
        let (tx, chunks) = mpsc::channel();
        thread::spawn(move || {
            let mut buf = vec![0_u8; READ_CHUNK];
            loop {
                match pipe.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let Some(chunk) = buf.get(..n) else { break };
                        if tx.send(chunk.to_vec()).is_err() {
                            break;
                        }
                    }
                    Err(err) if err.kind() == ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        });
        Self { chunks }
    }

    /// Returns everything read until the pipe closed, or what arrived by `deadline` if it stays
    /// open.
    fn collect(self, deadline: Instant) -> String {
        let mut bytes = Vec::new();
        while let Ok(chunk) = self
            .chunks
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            bytes.extend_from_slice(&chunk);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

#[cfg(all(test, unix))]
mod tests;
