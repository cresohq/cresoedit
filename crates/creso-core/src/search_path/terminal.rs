//! The `PATH` a new terminal of the user has.
//!
//! An app started from a launcher does not see what `~/.zshrc` or `~/.bashrc` add to `PATH`, so
//! the user's shell is asked. Not for running programs ([`super::enriched_dirs`] does that
//! without starting a shell), only for telling the user what works in their terminal.

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::unix::ffi::OsStrExt as _;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use crate::tool_install::read_output;

/// Longest a shell may take to start with the user's settings.
const SHELL_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 60 } else { 5 });
/// Around the value, to find it between whatever the user's settings print.
const START: &[u8] = b"<creso-path>";
const END: &[u8] = b"</creso-path>";
/// Prints `PATH`. `/bin/sh` does it, because shells such as fish keep their own form of it.
const PRINT_PATH: &str = r#"/bin/sh -c 'printf "<creso-path>%s</creso-path>" "$PATH"'"#;

/// The shell the user's terminal starts: `$SHELL`, or the system's default.
#[must_use]
pub fn terminal_shell() -> OsString {
    env::var_os("SHELL")
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| {
            OsString::from(if cfg!(target_os = "macos") {
                "/bin/zsh"
            } else {
                "/bin/sh"
            })
        })
}

/// The folders in the `PATH` of a new terminal. Blocking: starts the user's shell.
///
/// `None` when the shell does not say. An app started in a terminal has that terminal's `PATH`
/// already. Its shell is not asked: an interactive shell would reach for the terminal.
#[must_use]
pub fn terminal_dirs() -> Option<Vec<PathBuf>> {
    match File::open("/dev/tty") {
        Ok(_) => Some(env::split_paths(&env::var_os("PATH")?).collect()),
        // The usual case: no terminal belongs to this process.
        Err(err) => {
            tracing::debug!(%err, "Not started in a terminal: asking the shell for its PATH");
            ask(&terminal_shell(), SHELL_TIMEOUT)
        }
    }
}

fn ask(shell: &OsStr, timeout: Duration) -> Option<Vec<PathBuf>> {
    let mut command = Command::new(shell);
    // Terminals on macOS start login shells; elsewhere the desktop session is the login.
    if cfg!(target_os = "macos") {
        command.arg("-l");
    }
    command.args(["-i", "-c", PRINT_PATH]);
    let output = read_output(&mut command, timeout)
        .inspect_err(|err| tracing::warn!(?shell, %err, "Could not ask the shell for its PATH"))
        .ok()?;
    let path = OsStr::from_bytes(between(&output, START, END)?);
    Some(env::split_paths(path).collect())
}

/// What is between `start` and `end` in `text`.
fn between<'a>(text: &'a [u8], start: &[u8], end: &[u8]) -> Option<&'a [u8]> {
    let find = |text: &[u8], part: &[u8]| text.windows(part.len()).position(|at| at == part);
    let (_, rest) = text.split_at_checked(find(text, start)? + start.len())?;
    rest.get(..find(rest, end)?)
}

#[cfg(test)]
mod tests;
