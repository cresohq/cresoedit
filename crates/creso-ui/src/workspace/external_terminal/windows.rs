//! Opens Windows Terminal, or the Windows PowerShell or command prompt every Windows has.

use std::io::ErrorKind;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use tracing::{debug, warn};

/// `CREATE_NEW_CONSOLE`: a console program started by a windowed app needs its own window.
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

/// One way to open a terminal in the process working directory.
#[derive(Debug, PartialEq, Eq)]
struct TerminalLaunch {
    program: PathBuf,
    args: &'static [&'static str],
}

/// Every way to open a terminal, best first. Windows Terminal is found through its alias below
/// `%LOCALAPPDATA%`; the others by full path, never through `PATH`. `wt` splits its command line
/// at `;`, so it gets the folder as its working directory instead of as an argument.
fn candidates(local_app_data: Option<&Path>, system_root: &Path) -> Vec<TerminalLaunch> {
    let system = system_root.join("System32");
    let windows_terminal = local_app_data.map(|local| TerminalLaunch {
        program: local.join(r"Microsoft\WindowsApps\wt.exe"),
        args: &["-d", "."],
    });
    windows_terminal
        .into_iter()
        .chain([
            TerminalLaunch {
                program: system.join(r"WindowsPowerShell\v1.0\powershell.exe"),
                args: &["-NoLogo"],
            },
            TerminalLaunch {
                program: system.join("cmd.exe"),
                args: &[],
            },
        ])
        .collect()
}

/// Starts the first terminal that exists. Must run off the UI thread.
pub(super) fn spawn_external_terminal(cwd: &Path) -> Result<String, String> {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let root =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    // Shells show the verbatim form of a canonical path, and `cmd` refuses to start in it.
    let cwd = creso_ssh::path::plain(cwd);
    for candidate in candidates(local.as_deref(), &root) {
        let program = candidate.program.display().to_string();
        let mut command = Command::new(&candidate.program);
        creso_core::child_env::sanitize(&mut command);
        let spawned = command
            .args(candidate.args)
            .current_dir(&cwd)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn();
        match spawned {
            Ok(_) => return Ok(program),
            Err(err) if err.kind() == ErrorKind::NotFound => debug!(program, "not installed"),
            Err(err) => warn!(program, %err, "terminal did not start"),
        }
    }
    Err(tr!(
        "workspace.external_terminal.could_not_open_a_terminal",
        cwd
    ))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::candidates;

    #[test]
    fn windows_terminal_comes_first_and_nothing_is_searched_on_path() {
        let all = candidates(
            Some(Path::new(r"C:\Users\me\AppData\Local")),
            Path::new(r"C:\Windows"),
        );
        let programs: Vec<_> = all.iter().map(|launch| launch.program.clone()).collect();
        assert_eq!(
            programs,
            [
                r"C:\Users\me\AppData\Local\Microsoft\WindowsApps\wt.exe",
                r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
                r"C:\Windows\System32\cmd.exe",
            ]
            .map(PathBuf::from)
        );
        assert!(programs.iter().all(|program| program.is_absolute()));
        assert_eq!(candidates(None, Path::new(r"C:\Windows")).len(), 2);
    }

    #[test]
    fn the_fallbacks_exist_on_this_windows() -> Result<(), std::env::VarError> {
        let root = std::env::var("SystemRoot")?;
        for launch in candidates(None, Path::new(&root)) {
            assert!(launch.program.is_file(), "{}", launch.program.display());
        }
        Ok(())
    }
}
