//! Running a single command line (instead of an interactive shell) inside a PTY.
//!
//! Pure helpers: shell argument building and exit reporting, independent of any live PTY.

/// A command line to run through the user's shell, with extra environment variables.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandSpec {
    /// Command line handed to the shell (`$SHELL -c <command>`), so `&&`, pipes and `$VAR` work.
    pub command: String,
    /// Extra environment variables set for the shell and everything it starts.
    pub env: Vec<(String, String)>,
}

/// How a command session ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalExit {
    /// Process exit code (`1` when the process was killed by a signal).
    pub code: u32,
    /// Description of the terminating signal, if the process was killed by one.
    pub signal: Option<String>,
}

impl TerminalExit {
    /// `true` when the command exited normally with code `0`.
    pub const fn success(&self) -> bool {
        self.code == 0 && self.signal.is_none()
    }

    /// Short human-readable description (`"exit code 2"`, `"stopped (Interrupt: 2)"`).
    pub fn describe(&self) -> String {
        self.signal.as_ref().map_or_else(
            || format!("exit code {}", self.code),
            |signal| format!("stopped ({signal})"),
        )
    }

    /// Dimmed line appended to the terminal output once the command has ended.
    pub fn footer(&self) -> String {
        let text = self.signal.as_ref().map_or_else(
            || format!("[Task exited with code {}]", self.code),
            |signal| format!("[Task stopped: {signal}]"),
        );
        format!("\r\n\x1b[2m{text}\x1b[0m\r\n")
    }
}

impl From<&portable_pty::ExitStatus> for TerminalExit {
    fn from(status: &portable_pty::ExitStatus) -> Self {
        Self {
            code: status.exit_code(),
            signal: status.signal().map(str::to_owned),
        }
    }
}

/// File name of `shell` without directories or a Windows `.exe` suffix, lowercased.
pub(crate) fn shell_basename(shell: &str) -> String {
    let name = shell.rsplit(['/', '\\']).next().unwrap_or(shell);
    let lower = name.to_ascii_lowercase();
    lower
        .strip_suffix(".exe")
        .map_or_else(|| lower.clone(), str::to_owned)
}

/// Arguments that make `shell` run `command` once and exit.
///
/// `zsh` and `bash` run as interactive login shells (`-l -i`) so `PATH` changes from both the
/// profile and the rc file (`nvm`, `pyenv`, …) apply, as in the interactive terminal tabs.
/// `fish` always reads its config and only gets `-l`. `cmd.exe` uses `/C` and PowerShell
/// `-Command`; any other shell gets the POSIX `-c`.
pub fn shell_command_args(shell: &str, command: &str) -> Vec<String> {
    let flags: &[&str] = match shell_basename(shell).as_str() {
        "zsh" | "bash" => &["-l", "-i", "-c"],
        "fish" => &["-l", "-c"],
        "cmd" => &["/C"],
        "powershell" | "pwsh" => &["-NoLogo", "-Command"],
        _ => &["-c"],
    };
    flags
        .iter()
        .map(|flag| (*flag).to_owned())
        .chain(std::iter::once(command.to_owned()))
        .collect()
}

/// `true` for shells that should start as login shells in interactive terminal tabs.
pub(crate) fn is_login_shell(shell: &str) -> bool {
    matches!(shell_basename(shell).as_str(), "zsh" | "bash" | "fish")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_shells_get_login_flag() {
        assert_eq!(
            shell_command_args("/bin/zsh", "cargo test && echo ok"),
            ["-l", "-i", "-c", "cargo test && echo ok"]
        );
        assert_eq!(
            shell_command_args("/usr/local/bin/fish", "ls"),
            ["-l", "-c", "ls"]
        );
        assert_eq!(shell_command_args("bash", "ls"), ["-l", "-i", "-c", "ls"]);
        assert!(is_login_shell("/opt/homebrew/bin/bash"));
        assert!(!is_login_shell("/bin/sh"));
    }

    #[test]
    fn other_shells_use_platform_flags() {
        assert_eq!(shell_command_args("/bin/sh", "make"), ["-c", "make"]);
        assert_eq!(
            shell_command_args(r"C:\Windows\System32\cmd.exe", "npm run dev"),
            ["/C", "npm run dev"]
        );
        assert_eq!(
            shell_command_args("PWSH.EXE", "Get-Date"),
            ["-NoLogo", "-Command", "Get-Date"]
        );
    }

    #[test]
    fn exit_descriptions_and_footer() {
        let ok = TerminalExit {
            code: 0,
            signal: None,
        };
        assert!(ok.success());
        assert_eq!(ok.describe(), "exit code 0");
        assert_eq!(
            ok.footer(),
            "\r\n\x1b[2m[Task exited with code 0]\x1b[0m\r\n"
        );

        let failed = TerminalExit {
            code: 101,
            signal: None,
        };
        assert!(!failed.success());
        assert!(failed.footer().contains("code 101"));

        let killed = TerminalExit::from(&portable_pty::ExitStatus::with_signal("Interrupt: 2"));
        assert!(!killed.success());
        assert_eq!(killed.describe(), "stopped (Interrupt: 2)");
        assert!(killed.footer().contains("[Task stopped: Interrupt: 2]"));
    }
}
