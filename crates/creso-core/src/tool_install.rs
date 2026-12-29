//! Installs a missing command-line tool with a package manager.
//!
//! Finds the package manager on this machine and runs it. Which command installs which tool is
//! up to the caller (formatters: [`crate::formatter::install`]).
//!
//! Everything that touches the file system or starts a process waits for it, so call it on a
//! background thread.

use std::io::{self, Read as _, Seek as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use thiserror::Error;

mod process;

use process::Ended;
pub use process::{InstallCancel, read_output};

/// Lines of installer output kept for the error message (the end, where the error is).
const OUTPUT_MAX_LINES: usize = 12;
/// Characters of installer output kept for the error message.
const OUTPUT_MAX_CHARS: usize = 1_200;

/// The program that installs a tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installer {
    /// Homebrew (`brew install …`).
    Homebrew,
    /// The Rust toolchain manager (`rustup component add …`).
    Rustup,
    /// The Windows Package Manager (`winget install …`).
    WinGet,
}

impl Installer {
    /// Executable name.
    #[must_use]
    pub const fn program(self) -> &'static str {
        match self {
            Self::Homebrew => "brew",
            Self::Rustup => "rustup",
            Self::WinGet => "winget",
        }
    }

    /// Name shown to the user.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Homebrew => "Homebrew",
            Self::Rustup => "rustup",
            Self::WinGet => "WinGet",
        }
    }
}

/// How to install one package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallSpec {
    /// Executables that must be there after the install.
    pub tools: &'static [&'static str],
    /// What the command installs: the tool itself, or the toolchain that ships it (Go for `gofmt`).
    pub package: &'static str,
    /// Program that runs the install.
    pub installer: Installer,
    /// Arguments for [`Installer::program`].
    pub args: &'static [&'static str],
    /// Page with the tool's own install instructions.
    pub docs_url: &'static str,
}

impl InstallSpec {
    /// The command as the user would type it, for copying.
    #[must_use]
    pub fn command_line(&self) -> String {
        std::iter::once(self.installer.program())
            .chain(self.args.iter().copied())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Installers running now. Package managers lock their own state, so a second install with the
/// same installer would fail with a confusing lock error.
static RUNNING: Mutex<Vec<Installer>> = Mutex::new(Vec::new());

/// Marks an installer as running until dropped.
struct RunningInstall(Installer);

impl RunningInstall {
    fn start(installer: Installer) -> Option<Self> {
        let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
        if running.contains(&installer) {
            return None;
        }
        running.push(installer);
        Some(Self(installer))
    }
}

impl Drop for RunningInstall {
    fn drop(&mut self) {
        RUNNING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|installer| *installer != self.0);
    }
}

/// An install did not leave the tool ready to use.
#[derive(Debug, Error)]
pub enum InstallError {
    /// Another install with the same installer is still running.
    #[error("{0} is still busy with another install. Try again when it finishes.")]
    Busy(&'static str),
    /// The installer did not finish within the time limit.
    #[error("{0} did not finish in time")]
    Timeout(&'static str),
    /// The install was cancelled; the installer and its helpers were stopped.
    #[error("The install was cancelled")]
    Cancelled,
    /// The installer exited unsuccessfully; carries the end of its output.
    #[error("{0}")]
    Failed(String),
    /// The installer succeeded, but the tool is still not found.
    #[error("The install finished, but {0} was still not found")]
    StillMissing(&'static str),
    /// The installer could not be started or its output could not be read.
    #[error("Could not run the installer: {0}")]
    Io(#[from] io::Error),
}

/// Full path of executable `name` (without the `.exe` of Windows) on the enriched search path.
#[must_use]
pub fn find_program(name: &str) -> Option<PathBuf> {
    find_program_in(name, &crate::search_path::enriched_dirs())
}

fn find_program_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    dirs.iter()
        .map(|dir| dir.join(&name))
        .find(|path| path.is_file())
}

/// Runs the install of `spec` with `installer` and checks that its tools are found afterwards.
///
/// `installer` comes from [`find_program`]. It runs in `directory` (the document's folder, so
/// rustup adds rustfmt to the project's pinned toolchain).
///
/// [`InstallCancel::cancel`] on `cancel` stops the installer (with the processes it started)
/// and returns once it has exited, so the next install does not find the installer busy.
///
/// # Errors
///
/// Returns an error when the installer is busy, fails, times out, cannot run, or is cancelled,
/// or a tool is still missing.
pub fn run_install(
    spec: &InstallSpec,
    installer: &Path,
    directory: Option<&Path>,
    timeout: Duration,
    cancel: &InstallCancel,
) -> Result<(), InstallError> {
    let _running = RunningInstall::start(spec.installer)
        .ok_or_else(|| InstallError::Busy(spec.installer.display_name()))?;
    run_installer(spec, installer, directory, timeout, cancel)?;
    // The install may have created a folder the cached search path skipped.
    crate::search_path::invalidate();
    missing_tool_in(spec.tools, &crate::search_path::enriched_dirs())
        .map_or(Ok(()), |tool| Err(InstallError::StillMissing(tool)))
}

/// Whether every one of `tools` is installed now, looking past the cached search path. Blocking.
#[must_use]
pub fn is_installed(tools: &[&'static str]) -> bool {
    crate::search_path::invalidate();
    missing_tool_in(tools, &crate::search_path::enriched_dirs()).is_none()
}

/// The first of `tools` that is in none of `dirs`.
fn missing_tool_in(tools: &[&'static str], dirs: &[PathBuf]) -> Option<&'static str> {
    tools
        .iter()
        .copied()
        .find(|tool| find_program_in(tool, dirs).is_none())
}

fn run_installer(
    spec: &InstallSpec,
    installer: &Path,
    directory: Option<&Path>,
    timeout: Duration,
    cancel: &InstallCancel,
) -> Result<(), InstallError> {
    if cancel.is_cancelled() {
        return Err(InstallError::Cancelled);
    }
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    let mut command = Command::new(installer);
    crate::child_env::sanitize(&mut command);
    crate::child_env::hide_console(&mut command);
    command
        .args(spec.args)
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        // Homebrew: no auto-update before the install, no prompts, no hints.
        .env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .env("HOMEBREW_NO_ENV_HINTS", "1")
        .env("NONINTERACTIVE", "1");
    crate::search_path::apply(&mut command);
    #[cfg(unix)]
    process::own_group(&mut command);
    if let Some(directory) = directory.filter(|directory| directory.is_dir()) {
        command.current_dir(directory);
    }
    let mut child = command.spawn()?;
    let status = match process::wait(&mut child, timeout, cancel)? {
        Ended::Exited(status) => status,
        Ended::TimedOut => return Err(InstallError::Timeout(spec.installer.display_name())),
        Ended::Cancelled => return Err(InstallError::Cancelled),
    };
    if status.success() {
        return Ok(());
    }
    let read_all = |file: &mut std::fs::File| -> io::Result<Vec<u8>> {
        file.rewind()?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let output = install_output(&read_all(&mut stdout)?, &read_all(&mut stderr)?);
    Err(InstallError::Failed(if output.is_empty() {
        format!("{} exited with {status}", spec.installer.display_name())
    } else {
        output
    }))
}

/// The end of the installer's error output (or of its normal output when stderr is empty),
/// cut to a few lines for the error message.
fn install_output(stdout: &[u8], stderr: &[u8]) -> String {
    let stderr = String::from_utf8_lossy(stderr);
    let text = if stderr.trim().is_empty() {
        String::from_utf8_lossy(stdout)
    } else {
        stderr
    };
    let lines: Vec<&str> = text
        .lines()
        .map(last_overwrite)
        .filter(|line| !line.trim().is_empty())
        .collect();
    let tail = lines
        .get(lines.len().saturating_sub(OUTPUT_MAX_LINES)..)
        .unwrap_or_default()
        .join("\n");
    let skip = tail.chars().count().saturating_sub(OUTPUT_MAX_CHARS);
    if skip == 0 {
        tail
    } else {
        format!("…{}", tail.chars().skip(skip).collect::<String>())
    }
}

/// What a terminal shows of `line`: `winget` overwrites its progress after each `\r`.
fn last_overwrite(line: &str) -> &str {
    let line = line.trim_end_matches('\r');
    line.rsplit('\r').next().unwrap_or(line).trim_end()
}

#[cfg(test)]
mod tests;
