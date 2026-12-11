//! Locating and running the `gh` binary.

use std::env;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use tracing::debug;
use wait_timeout::ChildExt;

use crate::GhError;

/// Quick probes (`--version`, `auth status`).
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// Network calls (`pr list`, `pr merge`, `api`).
const COMMAND_TIMEOUT: Duration = Duration::from_secs(90);

/// Folders GUI-launched apps usually miss on `PATH`.
const EXTRA_BIN_DIRS: [&str; 4] = [
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/home/linuxbrew/.linuxbrew/bin",
    "/usr/bin",
];

/// Install and sign-in state of the GitHub CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GhStatus {
    /// `gh` is not installed.
    Missing,
    /// `gh` is installed but not signed in.
    SignedOut {
        /// Resolved binary.
        binary: PathBuf,
        /// First line of `gh --version`.
        version: Option<String>,
    },
    /// `gh` is installed and signed in.
    Ready {
        /// Resolved binary.
        binary: PathBuf,
        /// First line of `gh --version`.
        version: Option<String>,
        /// Signed-in account login, when `gh auth status` names it.
        account: Option<String>,
    },
}

impl GhStatus {
    /// Returns the binary when `gh` is installed and signed in.
    pub fn ready_binary(&self) -> Option<&Path> {
        match self {
            Self::Ready { binary, .. } => Some(binary),
            Self::Missing | Self::SignedOut { .. } => None,
        }
    }

    /// Returns `true` when `gh` can be used.
    pub const fn is_ready(&self) -> bool {
        matches!(self, Self::Ready { .. })
    }

    /// Short human-readable explanation for settings and empty states.
    pub fn describe(&self) -> String {
        match self {
            Self::Missing => String::from("GitHub CLI (gh) is not installed."),
            Self::SignedOut { .. } => String::from("GitHub CLI is installed but not signed in."),
            Self::Ready {
                account: Some(account),
                ..
            } => format!("Signed in as {account}."),
            Self::Ready { account: None, .. } => String::from("Signed in."),
        }
    }
}

/// Builds the search path used for `gh` (environment `PATH` plus common install folders).
fn search_path() -> String {
    let mut dirs_list: Vec<PathBuf> = Vec::new();
    if let Some(home) = dirs::home_dir() {
        dirs_list.push(home.join(".local/bin"));
        dirs_list.push(home.join("bin"));
    }
    dirs_list.extend(EXTRA_BIN_DIRS.iter().map(PathBuf::from));
    if let Some(existing) = env::var_os("PATH") {
        for dir in env::split_paths(&existing) {
            if !dir.as_os_str().is_empty() && !dirs_list.contains(&dir) {
                dirs_list.push(dir);
            }
        }
    }
    env::join_paths(&dirs_list).map_or_else(
        |_| env::var("PATH").unwrap_or_default(),
        |joined| joined.to_string_lossy().into_owned(),
    )
}

/// Finds the `gh` executable (`GH_BIN` override first).
pub fn resolve_gh() -> Option<PathBuf> {
    if let Ok(custom) = env::var("GH_BIN") {
        let path = PathBuf::from(custom);
        if path.is_file() {
            return Some(path);
        }
    }
    env::split_paths(&search_path())
        .map(|dir| dir.join("gh"))
        .find(|candidate| candidate.is_file())
}

/// Returns `true` when Homebrew is available for installing `gh`.
pub fn homebrew_available() -> bool {
    env::split_paths(&search_path()).any(|dir| dir.join("brew").is_file())
}

/// Shell command that installs `gh` (Homebrew where available).
pub fn gh_install_command(homebrew: bool) -> Option<&'static str> {
    homebrew.then_some("brew install gh")
}

/// Detects whether `gh` is installed and signed in. Blocking: run off the UI thread.
pub fn detect_gh() -> GhStatus {
    let Some(binary) = resolve_gh() else {
        return GhStatus::Missing;
    };
    detect_gh_at(binary)
}

fn detect_gh_at(binary: PathBuf) -> GhStatus {
    let cli = GhCli::new(binary.clone(), None);
    let version = cli
        .run_with_timeout(&["--version"], None, PROBE_TIMEOUT)
        .ok()
        .and_then(|out| out.lines().next().map(|line| line.trim().to_owned()))
        .filter(|line| !line.is_empty());
    let active = cli.run_capturing_output(&["auth", "status", "--active"], None, PROBE_TIMEOUT);
    let status = match active {
        Err(GhError::Command { message, .. })
            if message
                .lines()
                .any(|line| line.trim() == "unknown flag: --active") =>
        {
            cli.run_capturing_output(&["auth", "status"], None, PROBE_TIMEOUT)
        }
        status => status,
    };
    match status {
        Ok(out) => GhStatus::Ready {
            binary,
            version,
            account: parse_auth_account(&out.stdout).or_else(|| parse_auth_account(&out.stderr)),
        },
        Err(GhError::Command { message, .. }) => match parse_auth_account(&message) {
            Some(account) => GhStatus::Ready {
                binary,
                version,
                account: Some(account),
            },
            None => GhStatus::SignedOut { binary, version },
        },
        Err(_) => GhStatus::SignedOut { binary, version },
    }
}

/// Extracts the account from `gh auth status` output (`Logged in to github.com account NAME`).
pub(crate) fn parse_auth_account(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let rest = line.split("Logged in to").nth(1)?;
        let after = rest
            .split(" account ")
            .nth(1)
            .or_else(|| rest.split(" as ").nth(1))?;
        let name = after
            .split_whitespace()
            .next()?
            .trim_matches(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'));
        (!name.is_empty()).then(|| name.to_owned())
    })
}

/// A resolved `gh` binary bound to an optional working directory (the repository).
#[derive(Debug, Clone)]
pub struct GhCli {
    binary: PathBuf,
    cwd: Option<PathBuf>,
}

struct GhOutput {
    stdout: String,
    stderr: String,
}

impl GhCli {
    /// Creates a runner for `binary` in `cwd`.
    pub const fn new(binary: PathBuf, cwd: Option<PathBuf>) -> Self {
        Self { binary, cwd }
    }

    /// Resolves `gh` and binds it to the repository at `cwd`.
    ///
    /// # Errors
    ///
    /// Returns [`GhError::NotInstalled`] when `gh` cannot be found.
    pub fn for_repo(cwd: &Path) -> Result<Self, GhError> {
        resolve_gh()
            .map(|binary| Self::new(binary, Some(cwd.to_path_buf())))
            .ok_or(GhError::NotInstalled)
    }

    /// The working directory `gh` runs in.
    pub fn cwd(&self) -> Option<&Path> {
        self.cwd.as_deref()
    }

    /// Runs `gh` with `args` and returns stdout.
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when the process fails, times out, or exits non-zero.
    pub fn run(&self, args: &[&str]) -> Result<String, GhError> {
        self.run_with_timeout(args, None, COMMAND_TIMEOUT)
    }

    /// Runs `gh` with `stdin` piped in (used for `--body-file -`).
    ///
    /// # Errors
    ///
    /// Returns [`GhError`] when the process fails, times out, or exits non-zero.
    pub fn run_with_stdin(&self, args: &[&str], stdin: &str) -> Result<String, GhError> {
        self.run_with_timeout(args, Some(stdin), COMMAND_TIMEOUT)
    }

    fn run_with_timeout(
        &self,
        args: &[&str],
        stdin: Option<&str>,
        timeout: Duration,
    ) -> Result<String, GhError> {
        self.run_capturing_output(args, stdin, timeout)
            .map(|out| out.stdout)
    }

    fn run_capturing_output(
        &self,
        args: &[&str],
        stdin: Option<&str>,
        timeout: Duration,
    ) -> Result<GhOutput, GhError> {
        debug!(cwd = ?self.cwd, ?args, "Executing gh");
        let mut command = Command::new(&self.binary);
        creso_core::child_env::sanitize(&mut command);
        if let Some(cwd) = &self.cwd {
            command.current_dir(cwd);
        }
        let mut child = command
            .args(args)
            .env("PATH", search_path())
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("GH_PAGER", "cat")
            .env("NO_COLOR", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
            pipe.write_all(text.as_bytes())?;
        }
        let stdout = child.stdout.take().map(read_pipe);
        let stderr = child.stderr.take().map(read_pipe);
        let Some(status) = child.wait_timeout(timeout)? else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(GhError::Timeout(
                args.iter().take(2).copied().collect::<Vec<_>>().join(" "),
            ));
        };
        let stdout = stdout
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        let stderr = stderr
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        if status.success() {
            Ok(GhOutput { stdout, stderr })
        } else {
            Err(GhError::command(args, &stdout, &stderr))
        }
    }
}

fn read_pipe(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::{GhStatus, detect_gh_at, gh_install_command, parse_auth_account};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    #[test]
    fn detects_legacy_gh_that_reports_sign_in_on_stderr() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let binary = dir.path().join("gh");
        fs::write(
            &binary,
            r#"#!/bin/sh
case "$*" in
    '--version') printf '%s\n' 'gh version 2.23.0' ;;
    'auth status --active')
        printf '%s\n' 'unknown flag: --active' '' 'Usage: gh auth status [flags]' >&2
        exit 1 ;;
    'auth status')
        printf '%s\n' 'github.com' '  ✓ Logged in to github.com as hubot (oauth_token)' >&2 ;;
    *) exit 2 ;;
esac
"#,
        )?;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))?;

        assert_eq!(
            detect_gh_at(binary.clone()),
            GhStatus::Ready {
                binary,
                version: Some(String::from("gh version 2.23.0")),
                account: Some(String::from("hubot")),
            },
        );
        Ok(())
    }

    #[test]
    fn parses_current_and_legacy_auth_status_lines() {
        let current = "github.com\n  ✓ Logged in to github.com account octo-cat (keyring)\n";
        assert_eq!(parse_auth_account(current).as_deref(), Some("octo-cat"));
        let legacy = "github.com\n  ✓ Logged in to github.com as hubot (oauth_token)\n";
        assert_eq!(parse_auth_account(legacy).as_deref(), Some("hubot"));
        assert_eq!(parse_auth_account("You are not logged in"), None);
    }

    #[test]
    fn status_reports_ready_binary_only_when_signed_in() {
        let binary = PathBuf::from("/usr/bin/gh");
        let ready = GhStatus::Ready {
            binary: binary.clone(),
            version: None,
            account: Some(String::from("octo")),
        };
        assert_eq!(ready.ready_binary(), Some(binary.as_path()));
        assert_eq!(ready.describe(), "Signed in as octo.");
        let signed_out = GhStatus::SignedOut {
            binary,
            version: None,
        };
        assert!(signed_out.ready_binary().is_none());
        assert!(!GhStatus::Missing.is_ready());
    }

    #[test]
    fn install_command_needs_homebrew() {
        assert_eq!(gh_install_command(true), Some("brew install gh"));
        assert_eq!(gh_install_command(false), None);
    }
}
