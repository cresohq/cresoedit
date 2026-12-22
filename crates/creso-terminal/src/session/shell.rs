//! The shells local sessions start when the settings name none.

#[cfg(any(windows, test))]
use std::path::{Path, PathBuf};

/// The shell of a new interactive terminal: `$SHELL` or the platform's default on Unix, and
/// PowerShell on Windows.
pub(super) fn interactive_shell() -> String {
    #[cfg(unix)]
    {
        unix_shell()
    }
    #[cfg(windows)]
    {
        let folder = |name| std::env::var_os(name).map(PathBuf::from);
        windows_powershell(
            folder("ProgramFiles").as_deref(),
            folder("SystemRoot").as_deref(),
            Path::is_file,
        )
        .map_or_else(command_prompt, |shell| shell.display().to_string())
    }
}

/// The shell that runs a task's command line. On Windows this stays the command prompt: the
/// Windows PowerShell every system has does not know `&&`, which shared task files use.
pub(super) fn task_shell() -> String {
    #[cfg(unix)]
    {
        unix_shell()
    }
    #[cfg(windows)]
    {
        command_prompt()
    }
}

#[cfg(unix)]
fn unix_shell() -> String {
    if let Ok(shell) = std::env::var("SHELL")
        && !shell.trim().is_empty()
    {
        return shell;
    }
    if cfg!(target_os = "macos") {
        "/bin/zsh".to_owned()
    } else {
        "/bin/sh".to_owned()
    }
}

/// `COMSPEC`, never `SHELL`: a `SHELL` on Windows comes from Git Bash or Cygwin as a POSIX path
/// such as `/bin/bash.exe`, which Windows cannot start.
#[cfg(windows)]
fn command_prompt() -> String {
    std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_owned())
}

/// PowerShell 7 when its installer put it below `program_files`, otherwise the Windows
/// PowerShell below `system_root`. Both by full path, never through `PATH`, so a program of the
/// same name in a project folder is not started.
#[cfg(any(windows, test))]
fn windows_powershell(
    program_files: Option<&Path>,
    system_root: Option<&Path>,
    is_file: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let current = program_files.map(|dir| dir.join("PowerShell").join("7").join("pwsh.exe"));
    let built_in = system_root
        .unwrap_or_else(|| Path::new(r"C:\Windows"))
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    current
        .into_iter()
        .chain([built_in])
        .find(|shell| is_file(shell))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_shells_are_never_empty() {
        assert_ne!(interactive_shell().trim(), "");
        assert_ne!(task_shell().trim(), "");
    }

    #[test]
    fn windows_terminals_prefer_the_installed_powershell_7() {
        let programs = Path::new("programs");
        let system = Path::new("windows");
        let seven = programs.join("PowerShell").join("7").join("pwsh.exe");
        let built_in = system
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");

        let find = |is_file: &dyn Fn(&Path) -> bool| {
            windows_powershell(Some(programs), Some(system), is_file)
        };
        assert_eq!(find(&|_| true), Some(seven.clone()));
        assert_eq!(find(&|path| path != seven), Some(built_in.clone()));
        assert_eq!(find(&|_| false), None);
        assert_eq!(
            windows_powershell(None, Some(system), |_| true),
            Some(built_in)
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_uses_powershell_for_terminals_and_the_command_prompt_for_tasks() {
        use crate::command::shell_basename;

        let terminal = interactive_shell();
        assert!(Path::new(&terminal).is_absolute(), "{terminal}");
        assert!(
            matches!(shell_basename(&terminal).as_str(), "powershell" | "pwsh"),
            "{terminal}"
        );
        assert_eq!(shell_basename(&task_shell()), "cmd");
    }
}
