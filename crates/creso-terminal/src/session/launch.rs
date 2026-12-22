//! Launch settings for interactive, task and program sessions.

use super::shell::{interactive_shell, task_shell};
use super::{TerminalError, TerminalSession};
use crate::command::{CommandSpec, is_login_shell, shell_command_args};
use crate::remote::{self, RemoteRun};
use creso_core::config::TerminalSettings;
use portable_pty::CommandBuilder;
use std::ffi::OsStr;
use std::path::Path;

impl TerminalSession {
    /// Spawns a new interactive shell inside a native PTY.
    ///
    /// `rows` and `cols` are clamped to at least `2x10`. If `cwd` is `Some(dir)` and `dir`
    /// exists as a directory, the shell starts in that directory.
    ///
    /// # Errors
    ///
    /// Returns [`TerminalError::PtyOpen`] if the OS PTY cannot be opened or cloned, or
    /// [`TerminalError::SpawnShell`] if the shell process or reader thread fails to start.
    pub fn spawn(cwd: Option<&Path>, rows: u16, cols: u16) -> Result<Self, TerminalError> {
        Self::spawn_with_env(cwd, rows, cols, &[])
    }

    /// Like [`Self::spawn`], with extra environment variables for the shell (for example the
    /// project's active environment). They override inherited variables of the same name.
    ///
    /// # Errors
    ///
    /// Same as [`Self::spawn`].
    pub fn spawn_with_env(
        cwd: Option<&Path>,
        rows: u16,
        cols: u16,
        env: &[(String, String)],
    ) -> Result<Self, TerminalError> {
        Self::spawn_shell(
            cwd,
            rows,
            cols,
            env,
            "",
            TerminalSettings::DEFAULT_SCROLLBACK,
        )
    }

    /// Starts an interactive shell with the given history limit. An empty shell uses the
    /// system default (PowerShell on Windows), and SSH always uses the remote shell.
    ///
    /// # Errors
    ///
    /// Same as [`Self::spawn`].
    pub fn spawn_shell(
        cwd: Option<&Path>,
        rows: u16,
        cols: u16,
        env: &[(String, String)],
        shell: &str,
        scrollback: usize,
    ) -> Result<Self, TerminalError> {
        if let Some(cmd) = remote::command_for(cwd, RemoteRun::Shell, env)? {
            return Self::spawn_remote(cmd, cwd, rows, cols, false, scrollback);
        }
        let shell = if shell.is_empty() {
            interactive_shell()
        } else {
            shell.to_owned()
        };
        let mut cmd = CommandBuilder::new(&shell);
        if cfg!(unix) && is_login_shell(&shell) {
            cmd.arg("-l");
        }
        for (key, value) in env {
            cmd.env(key, value);
        }
        Self::spawn_with(cmd, cwd, rows, cols, false, scrollback)
    }

    /// Runs one command line through the user's shell inside a native PTY.
    ///
    /// The session ends when the command exits; [`Self::exit_status`] then reports how it
    /// ended and a dimmed `[Task exited with code N]` line is appended to the output.
    ///
    /// # Errors
    ///
    /// Same as [`Self::spawn`].
    pub fn spawn_command(
        cwd: Option<&Path>,
        rows: u16,
        cols: u16,
        spec: &CommandSpec,
    ) -> Result<Self, TerminalError> {
        Self::spawn_task(cwd, rows, cols, spec, TerminalSettings::DEFAULT_SCROLLBACK)
    }

    /// Like [`Self::spawn_command`] with a custom history limit.
    ///
    /// # Errors
    ///
    /// Same as [`Self::spawn_command`].
    pub fn spawn_task(
        cwd: Option<&Path>,
        rows: u16,
        cols: u16,
        spec: &CommandSpec,
        scrollback: usize,
    ) -> Result<Self, TerminalError> {
        Self::spawn_task_in_shell(cwd, rows, cols, spec, "", scrollback)
    }

    /// Runs a task with the selected local shell. Empty selects the system default
    /// (the command prompt on Windows). SSH projects always use their remote shell.
    ///
    /// # Errors
    ///
    /// Same as [`Self::spawn_task`].
    pub fn spawn_task_in_shell(
        cwd: Option<&Path>,
        rows: u16,
        cols: u16,
        spec: &CommandSpec,
        shell: &str,
        scrollback: usize,
    ) -> Result<Self, TerminalError> {
        if let Some(cmd) = remote::command_for(cwd, RemoteRun::Command(&spec.command), &spec.env)? {
            return Self::spawn_remote(cmd, cwd, rows, cols, true, scrollback);
        }
        let shell = if shell.is_empty() {
            task_shell()
        } else {
            shell.to_owned()
        };
        let mut cmd = CommandBuilder::new(&shell);
        for (key, value) in &spec.env {
            cmd.env(key, value);
        }
        if cfg!(windows) && crate::command::shell_basename(&shell) == "cmd" {
            // portable-pty escapes embedded quotes using CRT rules. cmd treats
            // those backslashes literally. Expand quotes inside cmd instead.
            cmd.env("CRESO_CMD_QUOTE", "\"");
            cmd.args(["/D", "/S", "/C"]);
            cmd.arg(spec.command.replace('"', "%CRESO_CMD_QUOTE%"));
        } else {
            cmd.args(shell_command_args(&shell, &spec.command));
        }
        Self::spawn_with(cmd, cwd, rows, cols, true, scrollback)
    }

    /// Runs `program` with `args` directly (not through the user's shell) inside a native PTY.
    ///
    /// Meant for helper programs such as a `tail` that follows a file. Unlike
    /// [`Self::spawn_command`], no exit line is appended: the session simply ends when the
    /// program closes the terminal. `program` is looked up on `PATH`.
    ///
    /// # Errors
    ///
    /// Same as [`Self::spawn`].
    pub fn spawn_program<S: AsRef<OsStr>>(
        program: &str,
        args: &[S],
        rows: u16,
        cols: u16,
    ) -> Result<Self, TerminalError> {
        Self::spawn_program_with_history(
            program,
            args,
            rows,
            cols,
            TerminalSettings::DEFAULT_SCROLLBACK,
        )
    }

    /// Like [`Self::spawn_program`] with a custom history limit.
    ///
    /// # Errors
    ///
    /// Same as [`Self::spawn_program`].
    pub fn spawn_program_with_history<S: AsRef<OsStr>>(
        program: &str,
        args: &[S],
        rows: u16,
        cols: u16,
        scrollback: usize,
    ) -> Result<Self, TerminalError> {
        let mut cmd = CommandBuilder::new(program);
        cmd.args(args);
        Self::spawn_with(cmd, None, rows, cols, false, scrollback)
    }

    /// Starts an `ssh` terminal for a remote folder and remembers that folder as its cwd.
    fn spawn_remote(
        cmd: CommandBuilder,
        cwd: Option<&Path>,
        rows: u16,
        cols: u16,
        report_exit: bool,
        scrollback: usize,
    ) -> Result<Self, TerminalError> {
        let mut session = Self::spawn_with(cmd, None, rows, cols, report_exit, scrollback)?;
        session.cwd = cwd.map(Path::to_path_buf);
        Ok(session)
    }
}
