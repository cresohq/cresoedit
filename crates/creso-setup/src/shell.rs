//! The parts of setup that talk to Windows itself: the Start menu shortcut and the check that no
//! file of the install is in use.

use std::path::{Path, PathBuf};

use crate::SetupError;

/// What setup asks of the system besides files and the registry. Tests use a fake.
pub trait Shell {
    /// Creates (or replaces) the shortcut `link` that starts `target` in `working_dir`.
    ///
    /// # Errors
    ///
    /// Returns [`SetupError::Shortcut`] when the shortcut cannot be written.
    fn create_shortcut(
        &self,
        link: &Path,
        target: &Path,
        working_dir: &Path,
    ) -> Result<(), SetupError>;

    /// The program the shortcut `link` starts, `None` when it is missing or unreadable.
    fn shortcut_target(&self, link: &Path) -> Option<PathBuf>;

    /// Whether another process has `file` open (a running `cresoedit.exe`, a viewer).
    fn in_use(&self, file: &Path) -> bool;

    /// Starts `program` (CresoEdit after an update) without waiting for it.
    ///
    /// # Errors
    ///
    /// When it cannot be started.
    fn start(&self, program: &Path) -> std::io::Result<()>;

    /// Opens the Start menu shortcut `link` as a click on it would (CresoEdit after an install):
    /// with the user's normal rights and environment, also when setup runs as administrator or
    /// has just changed the `PATH`.
    ///
    /// # Errors
    ///
    /// When it cannot be handed to Explorer.
    fn open_shortcut(&self, link: &Path) -> std::io::Result<()>;
}

/// The folder CresoEdit starts in: the user's profile (`profile`), never the install folder. A
/// program whose working folder is inside the install folder (a terminal, an SSH connection, an
/// agent CresoEdit started) would keep the next update from renaming it. Without a usable
/// profile, the folder that holds the install folder.
pub(crate) fn start_folder(profile: Option<PathBuf>, install_dir: &Path) -> PathBuf {
    profile
        .filter(|profile| profile.is_absolute() && !profile.starts_with(install_dir))
        .unwrap_or_else(|| {
            install_dir
                .parent()
                .map_or_else(|| install_dir.to_path_buf(), Path::to_path_buf)
        })
}

/// [`start_folder`] for the current user (`%USERPROFILE%`).
pub(crate) fn user_start_folder(install_dir: &Path) -> PathBuf {
    start_folder(
        std::env::var_os("USERPROFILE").map(PathBuf::from),
        install_dir,
    )
}

/// The real system: Windows PowerShell's `WScript.Shell` for shortcuts.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemShell;

#[cfg(windows)]
mod windows {
    use std::fs::{self, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    use super::{Shell, SystemShell};
    use crate::SetupError;

    /// Writes the shortcut named in the environment (no value is parsed as a command line).
    const CREATE_SCRIPT: &str = r"
$ErrorActionPreference = 'Stop'
$link = (New-Object -ComObject WScript.Shell).CreateShortcut($env:CRESO_SETUP_LINK)
$link.TargetPath = $env:CRESO_SETUP_TARGET
$link.WorkingDirectory = $env:CRESO_SETUP_WORKDIR
$link.IconLocation = $env:CRESO_SETUP_TARGET + ',0'
$link.Description = 'CresoEdit'
$link.Save()
";

    /// Prints the target of the shortcut named in the environment, base64 encoded UTF-8.
    const TARGET_SCRIPT: &str = r"
$ErrorActionPreference = 'Stop'
$target = (New-Object -ComObject WScript.Shell).CreateShortcut($env:CRESO_SETUP_LINK).TargetPath
[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes([string]$target))
";

    fn powershell(script: &str) -> Command {
        let mut command = Command::new(crate::powershell());
        command
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .stdin(Stdio::null());
        command
    }

    impl Shell for SystemShell {
        fn create_shortcut(
            &self,
            link: &Path,
            target: &Path,
            working_dir: &Path,
        ) -> Result<(), SetupError> {
            if let Some(parent) = link.parent() {
                fs::create_dir_all(parent)
                    .map_err(|err| SetupError::io("Could not create", parent, err))?;
            }
            let output = powershell(CREATE_SCRIPT)
                .env("CRESO_SETUP_LINK", link)
                .env("CRESO_SETUP_TARGET", target)
                .env("CRESO_SETUP_WORKDIR", working_dir)
                .output()
                .map_err(|err| SetupError::Shortcut(err.to_string()))?;
            if output.status.success() && link.is_file() {
                Ok(())
            } else {
                Err(SetupError::Shortcut(
                    String::from_utf8_lossy(&output.stderr).trim().to_owned(),
                ))
            }
        }

        fn shortcut_target(&self, link: &Path) -> Option<PathBuf> {
            if !link.is_file() {
                return None;
            }
            let output = powershell(TARGET_SCRIPT)
                .env("CRESO_SETUP_LINK", link)
                .output()
                .ok()
                .filter(|output| output.status.success())?;
            let encoded = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            let bytes = STANDARD.decode(encoded.as_bytes()).ok()?;
            String::from_utf8(bytes)
                .ok()
                .filter(|target| !target.is_empty())
                .map(PathBuf::from)
        }

        /// Asks to write `file` without sharing it. A running program's image refuses that with a
        /// sharing violation, as does a file another program holds open. Reading alone is not
        /// enough: Windows lets anyone read a running program, and renaming its folder works
        /// too. Opening for writing changes nothing in the file.
        fn in_use(&self, file: &Path) -> bool {
            /// `ERROR_SHARING_VIOLATION`.
            const SHARING_VIOLATION: i32 = 32;
            OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(file)
                .is_err_and(|err| err.raw_os_error() == Some(SHARING_VIOLATION))
        }

        /// Starts the program in the user's profile folder, detached from setup's console.
        fn start(&self, program: &Path) -> std::io::Result<()> {
            use std::os::windows::process::CommandExt as _;
            /// `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP`.
            const FLAGS: u32 = 0x0000_0008 | 0x0000_0200;
            let mut command = Command::new(program);
            if let Some(dir) = program.parent() {
                command.current_dir(super::user_start_folder(dir));
            }
            command
                .creation_flags(FLAGS)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map(drop)
        }

        /// Hands the shortcut to the running Explorer, which starts the program itself. A child of
        /// setup would get setup's administrator rights, its old `PATH`, and its output pipes, so
        /// a script reading them would wait until CresoEdit quits.
        fn open_shortcut(&self, link: &Path) -> std::io::Result<()> {
            fs::metadata(link)?;
            let system = std::env::var_os("SystemRoot")
                .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
            Command::new(system.join("explorer.exe"))
                .arg(link)
                .current_dir(&system)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map(drop)
        }
    }
}

/// Setup runs on Windows only; elsewhere the crate builds for its tests.
#[cfg(not(windows))]
impl Shell for SystemShell {
    fn create_shortcut(
        &self,
        _link: &Path,
        _target: &Path,
        _working_dir: &Path,
    ) -> Result<(), SetupError> {
        Err(SetupError::Shortcut(
            "shortcuts can only be created on Windows".into(),
        ))
    }

    fn shortcut_target(&self, _link: &Path) -> Option<PathBuf> {
        None
    }

    /// Other systems let setup replace files that are open; there is nothing to wait for.
    fn in_use(&self, _file: &Path) -> bool {
        false
    }

    fn start(&self, program: &Path) -> std::io::Result<()> {
        std::process::Command::new(program).spawn().map(drop)
    }

    fn open_shortcut(&self, _link: &Path) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::start_folder;

    #[test]
    fn the_app_never_starts_inside_its_install_folder() {
        let profile = std::env::temp_dir().join("me");
        let programs = profile.join("AppData").join("Local").join("Programs");
        let install = programs.join("CresoEdit");
        assert_eq!(start_folder(Some(profile.clone()), &install), profile);
        assert_eq!(start_folder(None, &install), programs);
        assert_eq!(start_folder(Some(install.join("bin")), &install), programs);
        assert_eq!(start_folder(Some(install.clone()), &install), programs);
        assert_eq!(
            start_folder(Some(PathBuf::from("relative")), &install),
            programs
        );
    }
}
