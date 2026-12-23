//! How to install `FFmpeg` on this machine: with a package manager that CresoEdit can run by
//! itself ([`creso_core::tool_install`]), or with a command for the user.

use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_core::tool_install::{
    self, InstallCancel, InstallError, InstallSpec, Installer, find_program,
};

/// `FFmpeg`'s own download page.
pub const DOWNLOAD_PAGE: &str = "https://ffmpeg.org/download.html";

/// The programs video playback runs.
const TOOLS: &[&str] = &["ffmpeg", "ffprobe"];

const HOMEBREW: InstallSpec = InstallSpec {
    tools: TOOLS,
    package: "FFmpeg",
    installer: Installer::Homebrew,
    args: &["install", "ffmpeg"],
    docs_url: DOWNLOAD_PAGE,
};

const WINGET: InstallSpec = InstallSpec {
    tools: TOOLS,
    package: "FFmpeg",
    installer: Installer::WinGet,
    args: &[
        "install",
        "--id",
        "Gyan.FFmpeg",
        "-e",
        // Only the community source: a blocked Microsoft Store source would fail the install.
        "--source",
        "winget",
        "--accept-package-agreements",
        "--accept-source-agreements",
    ],
    docs_url: DOWNLOAD_PAGE,
};

/// Package managers of Linux distributions with the command that installs `FFmpeg`. They need
/// `sudo`, so CresoEdit only shows the command.
const LINUX_COMMANDS: &[(&str, &str)] = &[
    ("apt", "sudo apt install ffmpeg"),
    ("dnf", "sudo dnf install ffmpeg"),
    ("pacman", "sudo pacman -S ffmpeg"),
    ("zypper", "sudo zypper install ffmpeg"),
    ("apk", "sudo apk add ffmpeg"),
];

/// Operating systems with their own ways to install `FFmpeg`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Platform {
    MacOs,
    Windows,
    /// Linux and other Unix systems.
    Linux,
}

impl Platform {
    const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }

    /// The package manager that installs `FFmpeg` without asking anything.
    const fn installer(self) -> &'static InstallSpec {
        match self {
            Self::MacOs | Self::Linux => &HOMEBREW,
            Self::Windows => &WINGET,
        }
    }
}

/// The way to install `FFmpeg` on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallOption {
    /// CresoEdit can run the install itself.
    Automatic {
        /// What to run.
        spec: &'static InstallSpec,
        /// Full path of the package manager.
        program: PathBuf,
    },
    /// The user has to install it, with this command when one fits the machine.
    Manual {
        /// The command to type in a terminal.
        command: Option<&'static str>,
    },
}

impl InstallOption {
    /// The install command to show and copy.
    #[must_use]
    pub fn command_line(&self) -> Option<String> {
        match self {
            Self::Automatic { spec, .. } => Some(spec.command_line()),
            Self::Manual { command } => command.map(ToOwned::to_owned),
        }
    }
}

/// Finds the way to install `FFmpeg` on this machine. Blocking: call it off the UI thread.
#[must_use]
pub fn install_option() -> InstallOption {
    option_for(Platform::current(), find_program)
}

fn option_for(platform: Platform, find: impl Fn(&str) -> Option<PathBuf>) -> InstallOption {
    let spec = platform.installer();
    if let Some(program) = find(spec.installer.program()) {
        return InstallOption::Automatic { spec, program };
    }
    let command = match platform {
        Platform::MacOs => Some("brew install ffmpeg"),
        Platform::Windows => Some("winget install Gyan.FFmpeg"),
        Platform::Linux => LINUX_COMMANDS
            .iter()
            .find(|(program, _)| find(program).is_some())
            .map(|(_, command)| *command),
    };
    InstallOption::Manual { command }
}

/// Whether both programs are installed now, looking past the cached search path. Blocking: call
/// it off the UI thread.
#[must_use]
pub fn is_installed() -> bool {
    tool_install::is_installed(TOOLS)
}

/// Runs the install of `spec` with `program`, unless its tools are there by now (the user ran the
/// command in a terminal). Blocking until it ended or `cancel` stopped it.
///
/// `winget` reports an error for a package that is already installed, and `brew` for one it
/// installed but could not finish setting up: with the tools in place, that is no failure.
///
/// # Errors
///
/// As [`tool_install::run_install`].
pub fn run(
    spec: &InstallSpec,
    program: &Path,
    timeout: Duration,
    cancel: &InstallCancel,
) -> Result<(), InstallError> {
    if tool_install::is_installed(spec.tools) {
        return Ok(());
    }
    match tool_install::run_install(spec, program, None, timeout, cancel) {
        Err(InstallError::Failed(_)) if tool_install::is_installed(spec.tools) => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use creso_core::tool_install::{InstallCancel, InstallError};

    use super::{HOMEBREW, InstallOption, InstallSpec, Platform, option_for, run};

    /// A program every machine that runs the tests has.
    const PRESENT: &str = if cfg!(windows) { "cmd" } else { "sh" };

    #[test]
    fn nothing_runs_when_the_tools_are_there_already() {
        let run = |tools| {
            let spec = InstallSpec { tools, ..HOMEBREW };
            let program = Path::new("/nonexistent/brew");
            run(
                &spec,
                program,
                Duration::from_secs(1),
                &InstallCancel::new(),
            )
        };
        assert!(run(&[PRESENT]).is_ok());
        let missing = run(&[PRESENT, "creso-no-such-tool"]);
        assert!(matches!(missing, Err(InstallError::Io(_))), "{missing:?}");
    }

    /// The option on `platform` when only `installed` programs are there.
    fn option(platform: Platform, installed: &[&str]) -> InstallOption {
        option_for(platform, |name| {
            installed
                .contains(&name)
                .then(|| Path::new("/bin").join(name))
        })
    }

    fn automatic(platform: Platform, installed: &[&str]) -> Option<(PathBuf, String)> {
        match option(platform, installed) {
            InstallOption::Automatic { spec, program } => {
                assert_eq!(spec.tools, ["ffmpeg", "ffprobe"]);
                Some((program, spec.command_line()))
            }
            InstallOption::Manual { .. } => None,
        }
    }

    #[test]
    fn homebrew_installs_on_macos_and_linux() {
        for platform in [Platform::MacOs, Platform::Linux] {
            assert_eq!(
                automatic(platform, &["apt", "brew"]),
                Some((
                    PathBuf::from("/bin/brew"),
                    String::from("brew install ffmpeg")
                ))
            );
        }
        assert_eq!(automatic(Platform::Windows, &["brew"]), None);
    }

    #[test]
    fn winget_installs_on_windows_without_questions() {
        assert_eq!(
            automatic(Platform::Windows, &["winget"]).map(|(_, command)| command),
            Some(String::from(
                "winget install --id Gyan.FFmpeg -e --source winget \
                 --accept-package-agreements --accept-source-agreements"
            ))
        );
        assert_eq!(automatic(Platform::MacOs, &["winget"]), None);
    }

    #[test]
    fn without_an_installer_the_command_fits_the_machine() {
        let command = |platform, installed: &[&str]| option(platform, installed).command_line();
        let is = |text: &str| Some(text.to_owned());
        assert_eq!(command(Platform::MacOs, &[]), is("brew install ffmpeg"));
        assert_eq!(
            command(Platform::Windows, &[]),
            is("winget install Gyan.FFmpeg")
        );
        for (program, expected) in [
            ("apt", "sudo apt install ffmpeg"),
            ("dnf", "sudo dnf install ffmpeg"),
            ("pacman", "sudo pacman -S ffmpeg"),
            ("zypper", "sudo zypper install ffmpeg"),
            ("apk", "sudo apk add ffmpeg"),
        ] {
            assert_eq!(command(Platform::Linux, &[program]), is(expected));
        }
        // An unknown distribution: only the download page helps.
        assert_eq!(command(Platform::Linux, &[]), None);
    }
}
