//! Logins without a master process, for OpenSSH for Windows: it cannot multiplex
//! (`ControlMaster` fails there), so every command logs in on its own.
//!
//! With a prompt handler, the first login asks through CresoEdit's window (host key, password,
//! passphrase), and the passwords and passphrases that worked answer every later login of the
//! connection from memory ([`crate::askpass::remember`]); later logins allow one password try,
//! so a password that changed meanwhile cannot lock the account. Terminals ask in the terminal.
//! Without a handler every `ssh` runs with `BatchMode=yes`: keys and `ssh-agent` log in, and
//! the host key must already be in `known_hosts`. Nothing falls back to running locally.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::shared::Owner;
use super::{Connection, READY_POLL, ssh_error_summary};
use crate::askpass::remember::{Remembered, recording, replaying};
use crate::askpass::{AskpassHandler, AskpassServer};
use crate::error::SshError;
use crate::runner::RunOutput;

/// The prompt channel of a connection, and whether it serves the first login.
#[derive(Debug)]
pub(super) struct Prompts {
    server: AskpassServer,
    first_login: bool,
}

/// Logs in to `host` and registers the connection. With `askpass`, prompts of the first login
/// go to it, and the answers that worked serve the later logins.
pub(super) fn connect(
    host: &str,
    askpass: Option<AskpassHandler>,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<Arc<Connection>, SshError> {
    let mut connection = Connection::new(host, None, None);
    let remembered = Arc::new(Remembered::default());
    let abort = Arc::new((Mutex::new(false), Condvar::new()));
    let prompted = askpass.is_some();
    if let Some(user) = askpass {
        let handler = recording(user, Arc::clone(&remembered));
        let server =
            AskpassServer::start_for_connect(Path::new(""), host, handler, Arc::clone(&abort));
        let server = server.inspect_err(|_| connection.close())?;
        set_prompts(
            &mut connection,
            Some(Prompts {
                server,
                first_login: true,
            }),
        );
    }
    let aborted = || *abort.0.lock().unwrap_or_else(PoisonError::into_inner);
    let result = login(&connection, cancel, &aborted, timeout);
    // Ends the first login's channel; a cancelled prompt held for it is released now.
    set_prompts(&mut connection, None);
    let login_shell = match result {
        Ok(login_shell) => login_shell,
        Err(error) => {
            connection.close();
            return Err(error);
        }
    };
    if prompted {
        remembered.login_succeeded();
        let server = AskpassServer::start(Path::new(""), host, replaying(remembered));
        let server = server.inspect_err(|_| connection.close())?;
        set_prompts(
            &mut connection,
            Some(Prompts {
                server,
                first_login: false,
            }),
        );
    }
    Connection::finish_login(connection, login_shell)
}

/// Replaces the prompt channel of a connection that is not shared yet.
fn set_prompts(connection: &mut Connection, prompts: Option<Prompts>) {
    *connection
        .prompts
        .get_mut()
        .unwrap_or_else(PoisonError::into_inner) = prompts;
}

impl Connection {
    /// How an `ssh` of the connection may ask. A terminal asks in itself; other commands ask
    /// through the channel (one password try after the first login), or never without one.
    pub(super) fn prompt_options(&self, command: &mut Command, tty: bool) {
        if tty {
            return;
        }
        if let Owner::Another(Some(env)) = &self.owner {
            command
                .envs(env.iter().map(|(name, value)| (name, value)))
                .args(["-o", "NumberOfPasswordPrompts=1"]);
            return;
        }
        let prompts = self.prompts.lock().unwrap_or_else(PoisonError::into_inner);
        channel_options(command, prompts.as_ref());
    }

    /// What makes an `ssh` of another program use the channel, if there is one.
    pub(super) fn prompts_env(&self) -> Option<Vec<(String, String)>> {
        if let Owner::Another(env) = &self.owner {
            return env.clone();
        }
        let prompts = self.prompts.lock().unwrap_or_else(PoisonError::into_inner);
        let text = |value: std::ffi::OsString| value.to_string_lossy().into_owned();
        let env = prompts.as_ref()?.server.env();
        Some(
            env.into_iter()
                .map(|(name, value)| (text(name), text(value)))
                .collect(),
        )
    }
}

fn channel_options(command: &mut Command, prompts: Option<&Prompts>) {
    match prompts {
        Some(prompts) => {
            command.envs(prompts.server.env());
            if !prompts.first_login {
                command.args(["-o", "NumberOfPasswordPrompts=1"]);
            }
        }
        None => {
            command.args(["-o", "BatchMode=yes"]);
        }
    }
}

/// Logs in once to check that commands can reach the host, and returns its login shell.
///
/// # Errors
///
/// Returns [`SshError::Cancelled`] when `cancel` is set or a prompt was cancelled (`aborted`),
/// [`SshError::ConnectFailed`] when the login fails or takes longer than `timeout`, or an I/O
/// error when `ssh` cannot start.
pub(super) fn login(
    connection: &Connection,
    cancel: &AtomicBool,
    aborted: &dyn Fn() -> bool,
    timeout: Duration,
) -> Result<String, SshError> {
    let mut command = connection.ssh_base(false);
    command.arg("echo $SHELL");
    let host = connection.host_name();
    let stopped = || cancel.load(Ordering::Acquire) || aborted();
    let output = run_cancellable(&mut command, &stopped, timeout).map_err(|error| match error {
        SshError::ConnectFailed { detail, .. } => SshError::ConnectFailed {
            host: host.to_owned(),
            detail,
        },
        other => other,
    })?;
    if !output.success() {
        let detail = ssh_error_summary(&String::from_utf8_lossy(&output.stderr));
        return Err(SshError::ConnectFailed {
            host: host.to_owned(),
            detail: if connection
                .prompts
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_some()
            {
                detail
            } else {
                login_detail(&detail)
            },
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// `detail` with what a login without prompts needs, when the failure came from a missing
/// prompt.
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
            "{detail} (without a prompt window, CresoEdit on Windows logs in with keys or \
             ssh-agent only, and the host must already be in known_hosts)"
        )
    } else {
        detail.to_owned()
    }
}

/// Runs `command` like [`crate::run_command`], but ends it when `stopped` says so or `timeout`
/// passes.
fn run_cancellable(
    command: &mut Command,
    stopped: &dyn Fn() -> bool,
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
        if stopped() {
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
        .inspect_err(|err| tracing::warn!(%err, "Could not read what ssh says at sign-in"))
        .ok()
}

#[cfg(test)]
mod tests;
