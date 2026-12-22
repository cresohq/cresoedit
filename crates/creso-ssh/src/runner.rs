//! Running POSIX shell scripts on a host: over SSH ([`crate::Connection`]) or, for tests, in a
//! local shell ([`LocalShell`]).

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::thread;

use crate::error::SshError;

/// Exit status and output of a finished script.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunOutput {
    /// Exit code, or `None` when the process was killed by a signal.
    pub status: Option<i32>,
    /// Standard output.
    pub stdout: Vec<u8>,
    /// Standard error.
    pub stderr: Vec<u8>,
}

impl RunOutput {
    /// Whether the script exited with code `0`.
    pub const fn success(&self) -> bool {
        matches!(self.status, Some(0))
    }

    /// The last non-empty line of standard error, for error messages.
    pub fn stderr_summary(&self) -> String {
        let text = String::from_utf8_lossy(&self.stderr);
        text.lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("command failed")
            .to_owned()
    }

    /// `Ok(self)` when the script succeeded, a [`SshError::Remote`] with its error output
    /// otherwise.
    ///
    /// # Errors
    ///
    /// Returns [`SshError::Remote`] when the exit code is not `0`.
    pub fn into_success(self) -> Result<Self, SshError> {
        if self.success() {
            Ok(self)
        } else {
            Err(SshError::Remote(self.stderr_summary()))
        }
    }
}

/// Something that runs POSIX `sh` scripts in the context of one host.
pub trait Runner: Send + Sync {
    /// The SSH destination this runner talks to (`"local"` for [`LocalShell`]).
    fn host(&self) -> &str;

    /// A command that runs `script` with `sh` on the host. Its standard streams are not set.
    ///
    /// # Errors
    ///
    /// Returns [`SshError::NotConnected`] when the host is not connected.
    fn command(&self, script: &str) -> Result<Command, SshError>;

    /// Maps a finished run to a connection error when the transport itself failed.
    fn transport_error(&self, _output: &RunOutput) -> Option<SshError> {
        None
    }

    /// Runs `script`, feeding it `stdin`, and waits for it to finish.
    ///
    /// # Errors
    ///
    /// Returns [`SshError::Io`] if the process cannot start, or the transport error from
    /// [`Self::transport_error`]. A script that ran and failed is **not** an error here; check
    /// [`RunOutput::success`].
    fn run(&self, script: &str, stdin: Option<&[u8]>) -> Result<RunOutput, SshError> {
        let mut command = self.command(script)?;
        let output = run_command(&mut command, stdin)?;
        self.transport_error(&output).map_or(Ok(output), Err)
    }
}

/// Spawns `command`, writes `stdin` from a helper thread (so a large reply cannot deadlock the
/// pipe), and collects its output.
///
/// # Errors
///
/// Returns [`SshError::Io`] if the process cannot be started or waited on.
pub fn run_command(command: &mut Command, stdin: Option<&[u8]>) -> Result<RunOutput, SshError> {
    command
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let writer = stdin.map(|bytes| {
        let pipe = child.stdin.take();
        let bytes = bytes.to_vec();
        thread::spawn(move || {
            if let Some(mut pipe) = pipe {
                // A closed pipe means the script exited early; its exit status says why.
                let _ = pipe.write_all(&bytes);
            }
        })
    });
    let output = collect(child)?;
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    Ok(output)
}

/// Reads standard output and error of `child` until it exits.
fn collect(mut child: Child) -> Result<RunOutput, SshError> {
    let stderr_pipe = child.stderr.take();
    let stderr_reader = thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut buffer);
        }
        buffer
    });
    let mut stdout = Vec::new();
    if let Some(mut pipe) = child.stdout.take() {
        pipe.read_to_end(&mut stdout)?;
    }
    let status = child.wait()?;
    let stderr = stderr_reader.join().unwrap_or_default();
    Ok(RunOutput {
        status: status.code(),
        stdout,
        stderr,
    })
}

pub(crate) fn local_shell() -> Command {
    #[cfg(windows)]
    {
        // Git for Windows supplies the POSIX tools used by the local host fixture.
        if let Some(root) = std::env::var_os("ProgramFiles") {
            let shell = std::path::PathBuf::from(root).join("Git/bin/sh.exe");
            if shell.is_file() {
                let mut command = Command::new(shell);
                crate::control::hide_console(&mut command);
                return command;
            }
        }
        let mut command = Command::new("sh.exe");
        crate::control::hide_console(&mut command);
        command
    }
    #[cfg(not(windows))]
    Command::new("/bin/sh")
}

/// Runs scripts in a local POSIX shell: the test fixture for remote file operations, and the
/// reference for what a host must provide.
#[derive(Debug, Clone, Default)]
pub struct LocalShell;

impl Runner for LocalShell {
    fn host(&self) -> &'static str {
        "local"
    }

    fn command(&self, script: &str) -> Result<Command, SshError> {
        let mut command = local_shell();
        // Keep POSIX script arguments literal when Git Bash calls a native Windows rg.
        #[cfg(windows)]
        command.env("MSYS2_ARG_CONV_EXCL", "/");
        command.arg("-c").arg(script);
        Ok(command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_scripts_with_stdin_and_reports_failures() -> Result<(), SshError> {
        let output = LocalShell.run("cat; echo done >&2", Some(b"hello"))?;
        assert!(output.success());
        assert_eq!(output.stdout, b"hello");
        assert_eq!(output.stderr_summary(), "done");

        let failed = LocalShell.run("echo 'boom' >&2; exit 3", None)?;
        assert_eq!(failed.status, Some(3));
        assert!(matches!(failed.into_success(), Err(SshError::Remote(m)) if m == "boom"));
        Ok(())
    }

    #[test]
    fn large_output_and_input_do_not_deadlock() -> Result<(), SshError> {
        let input = vec![b'x'; 1 << 20];
        let output = LocalShell.run("cat", Some(&input))?;
        assert_eq!(output.stdout.len(), input.len());
        Ok(())
    }
}
