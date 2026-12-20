//! Logins without a master process, for OpenSSH for Windows: it cannot multiplex
//! (`ControlMaster` fails there), so every command logs in on its own.
//!
//! There is no prompt channel either, so every `ssh` runs with `BatchMode=yes`: keys and
//! `ssh-agent` log in, and the host key must already be in `known_hosts`. A login that would
//! need a prompt fails with a message that says so; nothing falls back to running locally.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{Connection, READY_POLL, ssh_error_summary};
use crate::error::SshError;
use crate::runner::RunOutput;

/// Logs in once to check that commands can reach the host, and returns its login shell.
///
/// # Errors
///
/// Returns [`SshError::Cancelled`] when `cancel` is set, [`SshError::ConnectFailed`] when the
/// login fails or takes longer than `timeout`, or an I/O error when `ssh` cannot start.
pub(super) fn login(
    connection: &Connection,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<String, SshError> {
    let mut command = connection.ssh_base(false);
    command.arg("echo $SHELL");
    let host = connection.host_name();
    let output = run_cancellable(&mut command, cancel, timeout).map_err(|error| match error {
        SshError::ConnectFailed { detail, .. } => SshError::ConnectFailed {
            host: host.to_owned(),
            detail,
        },
        other => other,
    })?;
    if !output.success() {
        return Err(SshError::ConnectFailed {
            host: host.to_owned(),
            detail: login_detail(&ssh_error_summary(&String::from_utf8_lossy(&output.stderr))),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// `detail` with what a login on Windows needs, when the failure came from a missing prompt.
pub(super) fn login_detail(detail: &str) -> String {
    let lower = detail.to_ascii_lowercase();
    let needs_prompt = [
        "permission denied",
        "host key verification failed",
        "passphrase",
    ]
    .iter()
    .any(|sign| lower.contains(sign));
    if needs_prompt {
        format!(
            "{detail} (on Windows, CresoEdit logs in with keys or ssh-agent only, and the host \
             must already be in known_hosts: connect once with ssh in a terminal)"
        )
    } else {
        detail.to_owned()
    }
}

/// Runs `command` like [`crate::run_command`], but ends it when `cancel` is set or `timeout`
/// passes.
fn run_cancellable(
    command: &mut Command,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<RunOutput, SshError> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let started = Instant::now();
    let status = loop {
        if cancel.load(Ordering::Acquire) {
            stop(&mut child);
            return Err(SshError::Cancelled);
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > timeout {
            stop(&mut child);
            return Err(SshError::ConnectFailed {
                host: String::new(),
                detail: "timed out while logging in".to_owned(),
            });
        }
        thread::sleep(READY_POLL);
    };
    Ok(RunOutput {
        status: status.code(),
        stdout: stdout
            .and_then(|reader| reader.join().ok())
            .unwrap_or_default(),
        stderr: stderr
            .and_then(|reader| reader.join().ok())
            .unwrap_or_default(),
    })
}

fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Reads `pipe` to its end on a helper thread.
fn drain(pipe: Option<impl Read + Send + 'static>) -> Option<JoinHandle<Vec<u8>>> {
    let mut pipe = pipe?;
    thread::Builder::new()
        .name("creso-ssh-login-output".into())
        .spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            bytes
        })
        .ok()
}

#[cfg(test)]
mod tests;
