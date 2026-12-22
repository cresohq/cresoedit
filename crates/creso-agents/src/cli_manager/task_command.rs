//! What an install, update, or sign-in task runs.
//!
//! A CLI's own subcommands (`codex login`, `grok update`) start directly, without a shell, so
//! paths need no quoting and work the same on every platform. Vendor installers and package
//! managers are one-line scripts for the platform's shell: `sh`, or Windows PowerShell.

use std::path::{Path, PathBuf};

use super::shell_quote;

/// A command one task runs in the background.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TaskCommand {
    /// A script for the platform's shell.
    Shell(String),
    /// A CLI started directly. The next argument list is tried only when the one before failed.
    Program {
        binary: PathBuf,
        attempts: &'static [&'static [&'static str]],
    },
}

impl TaskCommand {
    pub(super) fn program(binary: &Path, attempts: &'static [&'static [&'static str]]) -> Self {
        Self::Program {
            binary: binary.to_owned(),
            attempts,
        }
    }

    /// The command as shown to the user before and while it runs.
    pub(super) fn display(&self) -> String {
        match self {
            Self::Shell(script) => script.clone(),
            Self::Program { binary, attempts } => {
                let quoted = shell_quote(&binary.display().to_string());
                attempts
                    .iter()
                    .map(|args| format!("{quoted} {}", args.join(" ")))
                    .collect::<Vec<_>>()
                    .join(" || ")
            }
        }
    }

    /// The processes to start in order, each only when the one before failed.
    pub(super) fn processes(&self) -> Vec<(PathBuf, Vec<&str>)> {
        match self {
            Self::Shell(script) => {
                let (shell, flags) = platform_shell();
                let args = flags.iter().copied().chain([script.as_str()]).collect();
                vec![(shell, args)]
            }
            Self::Program { binary, attempts } => attempts
                .iter()
                .map(|args| (binary.clone(), args.to_vec()))
                .collect(),
        }
    }
}

/// The shell that runs [`TaskCommand::Shell`] scripts, with the flags before the script.
#[cfg(not(windows))]
fn platform_shell() -> (PathBuf, &'static [&'static str]) {
    (PathBuf::from("/bin/sh"), &["-c"])
}

/// The Windows PowerShell of this Windows installation, never one found on `PATH`. The policy
/// applies to this one process: the default one refuses the script modules installers unpack
/// archives with, and npm's `npm.ps1`.
#[cfg(windows)]
fn platform_shell() -> (PathBuf, &'static [&'static str]) {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    (
        root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        &[
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cli_starts_directly_with_one_process_per_attempt() {
        let binary = Path::new("/tools & more/it's/grok");
        let command = TaskCommand::program(binary, &[&["login"], &["login", "--device-auth"]]);
        assert_eq!(
            command.processes(),
            [
                (binary.to_owned(), vec!["login"]),
                (binary.to_owned(), vec!["login", "--device-auth"]),
            ]
        );
        assert_eq!(
            command.display(),
            r"'/tools & more/it'\''s/grok' login || '/tools & more/it'\''s/grok' login --device-auth"
        );
    }

    #[test]
    fn a_script_runs_in_the_platform_shell() {
        let command = TaskCommand::Shell(String::from("npm update -g x"));
        assert_eq!(command.display(), "npm update -g x");
        let processes = command.processes();
        assert_eq!(processes.len(), 1);
        for (shell, args) in processes {
            assert!(shell.is_absolute());
            assert!(shell.is_file(), "{}", shell.display());
            assert_eq!(args.last(), Some(&"npm update -g x"));
        }
    }

    #[cfg(windows)]
    #[test]
    fn powershell_runs_a_script_and_reports_its_failure() -> std::io::Result<()> {
        for (script, success) in [("$PSVersionTable | Out-Null", true), ("throw 'no'", false)] {
            let command = TaskCommand::Shell(script.to_owned());
            for (shell, args) in command.processes() {
                let output = super::super::build_cli_command(&shell, &args, false, &[]).output()?;
                assert_eq!(output.status.success(), success, "{script}");
            }
        }
        Ok(())
    }
}
