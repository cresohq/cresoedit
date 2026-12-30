//! `cresocli update`, and the notice about a newer release when a chat starts.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;

use creso_core::clock::unix_secs;
use creso_core::{APP_VERSION, AppConfig};
use creso_update::{CliInstall, ManagedCli, Package, UpdateError, Version};

/// File in the state folder with the last check. The app keeps its own.
const CHECK_FILE: &str = "last-cresocli-update-check";
const CARGO_COMMAND: &str =
    "cargo install --locked --git https://github.com/cresohq/cresoedit creso-cli";

/// What the last check found.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LastCheck {
    /// Unix time in seconds.
    time: u64,
    /// The latest release this installation can get, if there was one.
    latest: Option<Version>,
}

impl LastCheck {
    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        Some(Self {
            time: lines.next()?.trim().parse().ok()?,
            latest: lines
                .next()
                .and_then(|line| Version::parse(line.trim()).ok()),
        })
    }

    fn read(path: &Path) -> Option<Self> {
        Self::parse(&fs::read_to_string(path).ok()?)
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let latest = self.latest.as_ref().map_or_default(Version::to_string);
        fs::write(path, format!("{}\n{latest}\n", self.time))
    }
}

/// The daily check for a newer release. It runs beside the chat and never delays it: a release
/// found by an earlier check is known at once, a new one is reported when the chat ends.
#[derive(Default)]
pub(crate) struct UpdateCheck {
    known: Option<String>,
    found: Option<mpsc::Receiver<String>>,
}

impl UpdateCheck {
    /// Reads the last check and starts a new one when it is due. Does nothing for a development
    /// build or when **Check for updates automatically** is off.
    pub(crate) fn start() -> Self {
        let Some(install) = current_install().filter(|install| *install != CliInstall::Development)
        else {
            return Self::default();
        };
        if cfg!(windows)
            && let CliInstall::Standalone(program) = &install
        {
            creso_update::clean_replaced_cli(program);
        }
        let checks_on = AppConfig::load_checked(&AppConfig::default_config_path())
            .map_or(true, |loaded| loaded.config.auto_check_updates);
        if !checks_on {
            return Self::default();
        }
        let path = creso_core::app_state_dir().join(CHECK_FILE);
        let last = LastCheck::read(&path);
        let known = last
            .as_ref()
            .and_then(|last| notice(APP_VERSION, last.latest.as_ref()?, &install));
        let now = unix_secs();
        let due = creso_update::seconds_until_due(last.map(|last| last.time), now) == 0;
        let found = due.then(|| check_in_background(install, path, now));
        Self { known, found }
    }

    /// The notice for the start of the chat.
    pub(crate) fn known(&self) -> Option<&str> {
        self.known.as_deref()
    }

    /// The notice for the end of the chat, unless the start already had one.
    pub(crate) fn found_meanwhile(&self) -> Option<String> {
        if self.known.is_some() {
            return None;
        }
        self.found.as_ref()?.try_recv().ok()
    }
}

/// Asks GitHub on its own thread. Without a network nothing is recorded or said, and the next
/// chat tries again.
fn check_in_background(install: CliInstall, path: PathBuf, now: u64) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    let _ = thread::Builder::new()
        .name(String::from("creso-cli-updates"))
        .spawn(move || {
            let Ok(release) = creso_update::fetch_latest_release() else {
                return;
            };
            // A release without a package for this computer is nothing `cresocli update` can install.
            let obtainable = !matches!(install, CliInstall::Standalone(_))
                || creso_update::cli_package(&release).is_some();
            let last = LastCheck {
                time: now,
                latest: obtainable.then_some(release.version),
            };
            let _ = last.write(&path);
            if let Some(text) = last
                .latest
                .and_then(|latest| notice(APP_VERSION, &latest, &install))
            {
                let _ = tx.send(text);
            }
        });
    rx
}

/// The line about `latest`; `None` when it is not newer than `current`.
fn notice(current: &str, latest: &Version, install: &CliInstall) -> Option<String> {
    is_newer(current, latest).then(|| {
        format!(
            "[update] cresocli {latest} is available (this is {current}). {}",
            how_to_update(install)
        )
    })
}

fn is_newer(current: &str, latest: &Version) -> bool {
    Version::parse(current).is_ok_and(|current| *latest > current)
}

/// How the user updates an installation of this kind.
fn how_to_update(install: &CliInstall) -> String {
    match install {
        CliInstall::Standalone(_) => String::from("Run `cresocli update` to install it."),
        CliInstall::Homebrew => String::from("Run `brew upgrade cresocli` to install it."),
        CliInstall::Cargo => format!("Run `{CARGO_COMMAND}` to install it."),
        CliInstall::System => {
            String::from("Install it with the package manager that installed cresocli.")
        }
        CliInstall::Development => String::from("Pull and build the checkout to get it."),
    }
}

/// Runs `cresocli update`.
pub(crate) fn run_update(out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    match update(out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(update_err) => {
            let _ = writeln!(err, "error: {}", explain(&update_err));
            ExitCode::FAILURE
        }
    }
}

fn update(out: &mut dyn Write) -> Result<(), UpdateError> {
    let install = current_install().ok_or(UpdateError::NoPackage)?;
    let release = creso_update::fetch_latest_release()?;
    if !is_newer(APP_VERSION, &release.version) {
        writeln!(out, "cresocli {APP_VERSION} is up to date.")?;
        return Ok(());
    }
    let CliInstall::Standalone(program) = &install else {
        if let Some(text) = notice(APP_VERSION, &release.version, &install) {
            writeln!(out, "{text}")?;
        }
        return Ok(());
    };
    let package = creso_update::cli_package(&release).ok_or(UpdateError::NoPackage)?;
    writeln!(out, "Downloading cresocli {}...", release.version)?;
    out.flush()?;
    install_update(&package, &release.version, program)?;
    writeln!(
        out,
        "Updated cresocli {APP_VERSION} to {}. What is new: {}",
        release.version, release.page_url
    )?;
    Ok(())
}

/// Replaces `program`. If the app installed it, the app is still the one that can remove it.
fn install_update(package: &Package, version: &Version, program: &Path) -> Result<(), UpdateError> {
    std::env::home_dir().map_or_else(
        || creso_update::apply_cli_update(package, version, program),
        |home| {
            ManagedCli::new(&home, &creso_core::app_state_dir())
                .apply_update(package, version, program)
        },
    )
}

fn explain(err: &UpdateError) -> String {
    match err {
        UpdateError::NotWritable(dir) => format!(
            "no permission to write to {}. Run the update as a user who may, for example {}.",
            dir.display(),
            if cfg!(windows) {
                "in a terminal opened as administrator"
            } else {
                "with sudo"
            }
        ),
        other => other.to_string(),
    }
}

fn current_install() -> Option<CliInstall> {
    let exe = std::env::current_exe().ok()?;
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".cargo")));
    Some(CliInstall::detect(&exe, cargo_home.as_deref()))
}

#[cfg(test)]
mod tests;
