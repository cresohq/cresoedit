//! Checks one at a time: a lock shared by every Pilot run on this computer.
//!
//! Several runs that build and test at the same time overload the machine, and tests with
//! deadlines then fail for no reason. Each run gets [`GATE_ENV_VAR`] with the path of a small
//! script ([`script_text`]) that starts `cresoedit --pilot-gate <lock> -- <command>`. The gate
//! waits until it holds the lock file, runs the command with its output and exit code, and ends.
//! The operating system releases the lock when the gate ends, also when it crashes or is killed.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::Instant;

use thiserror::Error;

#[cfg(any(windows, test))]
mod program;

/// Variable every run gets with the path of the gate script.
pub const GATE_ENV_VAR: &str = "CRESO_PILOT_GATE";
/// First argument that starts the binary as the gate.
pub const GATE_CLI_ARG: &str = "--pilot-gate";
/// Set for the gated command, so a gate started inside it runs right away instead of waiting
/// for itself.
const HELD_ENV_VAR: &str = "CRESO_PILOT_GATE_HELD";
const LOCK_FILE_NAME: &str = "checks.lock";
#[cfg(windows)]
const SCRIPT_NAME: &str = "creso-pilot-gate.cmd";
#[cfg(not(windows))]
const SCRIPT_NAME: &str = "creso-pilot-gate";

/// Note added to a run's first prompt while the gate is on.
#[cfg(windows)]
pub const GATE_NOTE: &str = r#"Shared computer: run project-wide checks through the checks gate. In PowerShell use `& $env:CRESO_PILOT_GATE cargo test --workspace`. In cmd use `"%CRESO_PILOT_GATE%" cargo test --workspace`. For shell scripts pass the shell explicitly, for example `& $env:CRESO_PILOT_GATE bash ./scripts/check.sh`. Wait for the gate even if another run takes many minutes. It forwards output and exit status."#;
/// Note added to a run's first prompt while the gate is on.
#[cfg(not(windows))]
pub const GATE_NOTE: &str = r#"Shared computer: other Creso Pilot runs work on this machine at the same time. Run every command that builds or tests the whole project (the full checks, quick checks, test suites, release builds) through the checks gate: `"$CRESO_PILOT_GATE" <command>`, for example `"$CRESO_PILOT_GATE" ./scripts/check.sh`. It waits until no other run is checking, then runs the command with its normal output and exit code. Waiting can take many minutes: start it in the background if your shell tool has a time limit, and wait for it. Short commands (git, formatters, a single test) run directly."#;

/// Why the gate could not run a command.
#[derive(Debug, Error)]
pub enum GateError {
    /// The arguments are not `<lock> -- <command> [args…]`.
    #[error("usage: cresoedit {GATE_CLI_ARG} <lock file> -- <command> [args...]")]
    Usage,
    /// The lock file could not be opened or locked.
    #[error("could not lock {path}: {source}")]
    Lock {
        /// Lock file.
        path: PathBuf,
        /// Cause.
        source: io::Error,
    },
    /// The command could not be started.
    #[error("could not start {command}: {source}")]
    Spawn {
        /// Program name.
        command: String,
        /// Cause.
        source: io::Error,
    },
}

/// Lock file shared by all projects under `pilot_dir`.
pub fn lock_path(pilot_dir: &Path) -> PathBuf {
    pilot_dir.join(LOCK_FILE_NAME)
}

/// Gate script under `pilot_dir`.
pub fn script_path(pilot_dir: &Path) -> PathBuf {
    pilot_dir.join(SCRIPT_NAME)
}

/// The binary the gate runs as.
///
/// The Windows package ships `cresoedit.exe` without a console (so the Explorer opens no console
/// window) and a console copy as `bin\cresoedit.exe`. The gate
/// forwards a command's console output and starts console programs, so it uses the copy when
/// there is one. Elsewhere, and in builds without the copy, it is `exe` itself.
pub fn console_exe(exe: &Path) -> PathBuf {
    if cfg!(windows)
        && let (Some(folder), Some(name)) = (exe.parent(), exe.file_name())
    {
        let console = folder.join("bin").join(name);
        if console.is_file() {
            return console;
        }
    }
    exe.to_path_buf()
}

/// Quotes `text` for a POSIX shell.
#[cfg(not(windows))]
fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The gate script: starts `exe` as the gate with `lock` and passes on every argument.
#[cfg(windows)]
pub fn script_text(_exe: &Path, _lock: &Path) -> String {
    // Keep the batch file ASCII even when the executable and profile paths are
    // Unicode. cmd expands the environment and script directory at invocation.
    format!(
        "@echo off\r\nsetlocal DisableDelayedExpansion\r\n\"%CRESO_PILOT_EXE%\" {GATE_CLI_ARG} \"%~dp0{LOCK_FILE_NAME}\" -- %*\r\nexit /b %errorlevel%\r\n"
    )
}

/// Quotes the binary and lock paths for a POSIX shell.
#[cfg(not(windows))]
pub fn script_text(exe: &Path, lock: &Path) -> String {
    format!(
        "#!/bin/sh\n# Written by CresoEdit: runs a command once no other Creso Pilot run is checking.\nexec {} {GATE_CLI_ARG} {} -- \"$@\"\n",
        sh_quote(&exe.to_string_lossy()),
        sh_quote(&lock.to_string_lossy()),
    )
}

/// Writes the gate script for `exe` under `pilot_dir` when it is missing or different, and
/// returns its path. Blocking: call it off the UI thread.
///
/// # Errors
/// When the folder or the script cannot be written.
pub fn install_script(pilot_dir: &Path, exe: &Path) -> io::Result<PathBuf> {
    let path = script_path(pilot_dir);
    let text = script_text(exe, &lock_path(pilot_dir));
    if fs::read_to_string(&path).is_ok_and(|old| old == text) {
        return Ok(path);
    }
    fs::create_dir_all(pilot_dir)?;
    let mut file = tempfile::NamedTempFile::new_in(pilot_dir)?;
    file.write_all(text.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o755))?;
    }
    creso_core::sharing::persist(file, &path)?;
    Ok(path)
}

/// The first prompt of a run, with [`GATE_NOTE`] when the gate is on.
pub fn with_gate_note(prompt: String, gate_on: bool) -> String {
    if gate_on && !prompt.is_empty() {
        format!("{prompt}\n\n{GATE_NOTE}\n")
    } else {
        prompt
    }
}

/// Splits `<lock> -- <command> [args…]` (the arguments after [`GATE_CLI_ARG`]).
///
/// # Errors
/// [`GateError::Usage`] when the separator or the command is missing.
pub fn parse_args(
    args: impl IntoIterator<Item = OsString>,
) -> Result<(PathBuf, Vec<OsString>), GateError> {
    let mut args = args.into_iter();
    let lock = args.next().ok_or(GateError::Usage)?;
    if args.next().is_none_or(|sep| sep != "--") {
        return Err(GateError::Usage);
    }
    let command: Vec<OsString> = args.collect();
    if command.is_empty() {
        return Err(GateError::Usage);
    }
    Ok((PathBuf::from(lock), command))
}

/// Runs the gate when the binary was started as `cresoedit --pilot-gate …`; returns the exit
/// code. `None` for any other start.
pub fn run_cli_if_requested() -> Option<u8> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != GATE_CLI_ARG {
        return None;
    }
    let held = std::env::var_os(HELD_ENV_VAR).is_some();
    let result = parse_args(args).and_then(|(lock, command)| {
        run_gated(&lock, &command, held, |holder| {
            let who = if holder.is_empty() {
                String::from("another run")
            } else {
                holder.to_owned()
            };
            say(&format!(
                "waiting for the checks of {who} to finish (one run checks at a time)…"
            ));
        })
    });
    match result {
        Ok(code) => Some(code),
        Err(err) => {
            say(&err.to_string());
            Some(match err {
                GateError::Spawn { .. } => 127,
                GateError::Usage | GateError::Lock { .. } => 2,
            })
        }
    }
}

/// One line on standard error, where the agent sees it next to the command's output.
fn say(message: &str) {
    let _ = writeln!(io::stderr(), "Creso Pilot gate: {message}");
}

/// Runs `command` while holding the lock at `lock` and returns its exit code.
///
/// Calls `waiting` with the holder's description before it waits. With `held`, the caller
/// already holds the lock and the command runs right away.
///
/// # Errors
/// When the lock file cannot be locked or the command cannot be started.
pub fn run_gated(
    lock: &Path,
    command: &[OsString],
    held: bool,
    waiting: impl FnOnce(&str),
) -> Result<u8, GateError> {
    let (program, args) = command.split_first().ok_or(GateError::Usage)?;
    let _guard = if held {
        None
    } else {
        Some(acquire(lock, waiting)?)
    };
    #[cfg(windows)]
    let resolved = program::resolve(program, search_dirs());
    #[cfg(windows)]
    let program = resolved
        .as_deref()
        .map_or(program.as_os_str(), Path::as_os_str);
    let status = Command::new(program)
        .args(args)
        .env(HELD_ENV_VAR, "1")
        .status()
        .map_err(|source| GateError::Spawn {
            command: program.to_string_lossy().into_owned(),
            source,
        })?;
    Ok(exit_code(status))
}

/// Folders of the `PATH` the gate was started with.
#[cfg(windows)]
fn search_dirs() -> Vec<PathBuf> {
    std::env::var_os("PATH").map_or_else(Vec::new, |path| std::env::split_paths(&path).collect())
}

/// Opens and locks `path`, waiting while another process holds it. The lock lasts as long as
/// the returned file is open.
fn acquire(path: &Path, waiting: impl FnOnce(&str)) -> Result<File, GateError> {
    let lock_err = |source| GateError::Lock {
        path: path.to_path_buf(),
        source,
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(lock_err)?;
    }
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(lock_err)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            let mut holder = String::new();
            let _ = file.read_to_string(&mut holder);
            waiting(holder.trim());
            let started = Instant::now();
            file.lock().map_err(lock_err)?;
            say(&format!(
                "waited {}s, starting the command",
                started.elapsed().as_secs()
            ));
        }
        Err(TryLockError::Error(err)) => return Err(lock_err(err)),
    }
    // Who holds the lock, for the message of the next run that waits (best effort).
    let _ = file.set_len(0).and_then(|()| file.rewind());
    let _ = file.write_all(holder_text().as_bytes());
    Ok(file)
}

/// Describes this run: its Pilot slot and folder.
fn holder_text() -> String {
    let slot = std::env::var(crate::SLOT_ENV_VAR).map_or_else(
        |_| String::from("a run"),
        |slot| format!("Pilot slot {slot}"),
    );
    match std::env::current_dir() {
        Ok(dir) => format!("{slot} ({})", dir.display()),
        Err(_) => slot,
    }
}

/// The command's exit code; `128 + signal` when a signal ended it.
fn exit_code(status: ExitStatus) -> u8 {
    if let Some(code) = status.code() {
        return u8::try_from(code & 0xff).unwrap_or(1);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return u8::try_from(128 + (signal & 0x7f)).unwrap_or(1);
        }
    }
    1
}

#[cfg(test)]
mod tests;
