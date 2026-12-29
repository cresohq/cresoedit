//! The `cresocli` the app installs into a folder of the user, and any other one it finds.
//!
//! The app never overwrites, shadows, or removes a `cresocli` it did not install. A small record
//! names the file it installed: only that one can be removed. `cresocli update` keeps the file at
//! its place, so the record stays true.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use creso_core::search_path;
use creso_core::tool_install::read_output;
use semver::Version;
use tracing::{info, warn};

use super::{cli_package, put_program};
use crate::UpdateError;
use crate::apply::not_writable;
use crate::release::{Package, Release, fetch_release};
use crate::verify::fetch_verified;

const PROGRAM: &str = "cresocli";
/// The folder below the home folder, as in `docs/user/cli.md`.
const FOLDER: &str = ".local/bin";
/// Longest `cresocli --version` may take. macOS checks a new program online first.
const VERSION_TIMEOUT: Duration = Duration::from_secs(15);

/// Where the app installs `cresocli`, and where it notes that it did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedCli {
    program: PathBuf,
    record: PathBuf,
}

/// A `cresocli` on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundCli {
    /// Its file, or a link to it.
    pub path: PathBuf,
    /// The version it reports; `None` when it does not start.
    pub version: Option<Version>,
    /// Whether the app installed it and may remove it.
    pub by_app: bool,
}

/// What [`ManagedCli::look`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliReport {
    /// The installed `cresocli`.
    pub cli: Option<FoundCli>,
    /// What to add when the user's terminal does not find it.
    pub path_hint: Option<PathHint>,
}

/// How the user adds the folder of `cresocli` to the `PATH` of their shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathHint {
    /// The settings file of the shell.
    pub file: &'static str,
    /// The line to add to it.
    pub line: &'static str,
}

impl PathHint {
    fn for_shell(shell: &OsStr) -> Self {
        let export = r#"export PATH="$HOME/.local/bin:$PATH""#;
        let (file, line) = match Path::new(shell).file_name().and_then(OsStr::to_str) {
            Some("zsh") => ("~/.zshrc", export),
            // A terminal on macOS starts a login shell, which does not read ~/.bashrc.
            Some("bash") if cfg!(target_os = "macos") => ("~/.bash_profile", export),
            Some("bash") => ("~/.bashrc", export),
            Some("fish") => ("~/.config/fish/config.fish", "fish_add_path ~/.local/bin"),
            _ => ("~/.profile", export),
        };
        Self { file, line }
    }
}

/// The folders to look in.
struct Folders<T> {
    /// Known without asking anybody: `PATH` of the app and the usual install folders.
    known: Vec<PathBuf>,
    /// `PATH` of the app alone.
    process: Vec<PathBuf>,
    /// `PATH` of the user's terminal. Starts a shell, so it is only asked when the rest does not
    /// answer the question.
    terminal: T,
}

fn folders() -> Folders<impl Fn() -> Option<Vec<PathBuf>>> {
    let split = |path| std::env::split_paths(&path).collect::<Vec<_>>();
    let mut known = search_path::enriched_dirs().to_vec();
    known.extend(std::env::var_os("CARGO_HOME").map(|home| Path::new(&home).join("bin")));
    Folders {
        known,
        process: std::env::var_os("PATH").map_or_else(Vec::new, split),
        terminal: search_path::terminal_dirs,
    }
}

impl ManagedCli {
    /// The `cresocli` below the home folder `home`, with its record in the folder `state`.
    #[must_use]
    pub fn new(home: &Path, state: &Path) -> Self {
        Self {
            program: home.join(FOLDER).join(PROGRAM),
            record: state.join("installed-cresocli"),
        }
    }

    /// Where the app installs it.
    #[must_use]
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Looks for an installed `cresocli` and starts it to learn its version. Blocking.
    #[must_use]
    pub fn look(&self) -> CliReport {
        self.look_in(&folders(), &search_path::terminal_shell())
    }

    fn look_in(
        &self,
        folders: &Folders<impl Fn() -> Option<Vec<PathBuf>>>,
        shell: &OsStr,
    ) -> CliReport {
        let Some(path) = self.find(folders) else {
            return CliReport::default();
        };
        let in_folder = path == self.program;
        let path_hint =
            (in_folder && !self.terminal_finds_it(folders)).then(|| PathHint::for_shell(shell));
        CliReport {
            cli: Some(FoundCli {
                version: version_of(&path),
                by_app: in_folder && self.is_ours(),
                path,
            }),
            path_hint,
        }
    }

    /// The installed `cresocli`. Anything at the place of the app's own one counts, whether it
    /// can be started or not.
    fn find(&self, folders: &Folders<impl Fn() -> Option<Vec<PathBuf>>>) -> Option<PathBuf> {
        if fs::symlink_metadata(&self.program).is_ok() {
            return Some(self.program.clone());
        }
        // The user deleted it: a file that appears there later is not the app's.
        self.forget();
        let first_in = |dirs: &[PathBuf]| {
            dirs.iter()
                .map(|dir| dir.join(PROGRAM))
                .find(|path| path.is_absolute() && is_program(path))
        };
        first_in(&folders.known)
            .or_else(|| first_in(&folders.process))
            .or_else(|| first_in(&(folders.terminal)()?))
    }

    fn terminal_finds_it(&self, folders: &Folders<impl Fn() -> Option<Vec<PathBuf>>>) -> bool {
        let folder = self.program.parent();
        let lists = |dirs: &[PathBuf]| dirs.iter().any(|dir| Some(dir.as_path()) == folder);
        lists(&folders.process) || (folders.terminal)().is_some_and(|dirs| lists(&dirs))
    }

    /// Downloads the `cresocli` of the release `version`, checks it, and installs it. Blocking.
    ///
    /// # Errors
    /// [`UpdateError::CliExists`] when there is one already, [`UpdateError::NoPackage`] when the
    /// release has none for this computer, and when a step fails. Nothing is changed then.
    pub fn install(&self, version: &Version) -> Result<(), UpdateError> {
        let installed = self.install_with(&folders(), version, fetch_release, fetch_verified);
        // The folder may be new.
        search_path::invalidate();
        installed.inspect(|()| info!(%version, "Installed cresocli"))
    }

    fn install_with(
        &self,
        folders: &Folders<impl Fn() -> Option<Vec<PathBuf>>>,
        version: &Version,
        release: impl FnOnce(&Version) -> Result<Release, UpdateError>,
        fetch: impl FnOnce(&Package, &Path) -> Result<(), UpdateError>,
    ) -> Result<(), UpdateError> {
        if let Some(path) = self.find(folders) {
            return Err(UpdateError::CliExists(path));
        }
        let package = cli_package(&release(version)?).ok_or(UpdateError::NoPackage)?;
        let folder = self.program.parent().unwrap_or_else(|| Path::new("/"));
        let new_folders = create_folders(folder)?;
        let result = put_program(&package, version, &self.program, fetch, |new| {
            // Unlike a rename, a link never replaces what appeared there in the meantime.
            fs::hard_link(new, &self.program)
        })
        .map_err(|err| match err {
            UpdateError::Io(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                UpdateError::CliExists(self.program.clone())
            }
            other => other,
        })
        .and_then(|()| {
            self.remember().inspect_err(|_| {
                // Without its record, the app could never remove it.
                let _ = fs::remove_file(&self.program);
            })
        });
        if result.is_err() {
            remove_folders(&new_folders);
        }
        result
    }

    /// Removes the `cresocli` the app installed, and nothing else. Does nothing when there is
    /// none, or when the file there is not the app's. Blocking.
    ///
    /// # Errors
    /// When the file cannot be deleted.
    pub fn remove(&self) -> Result<(), UpdateError> {
        if self.is_ours() {
            fs::remove_file(&self.program)
                .map_err(|err| not_writable(err.into(), self.program.parent()))?;
            self.forget();
            info!("Removed cresocli");
        }
        Ok(())
    }

    /// Whether the app installed the file that is there now.
    fn is_ours(&self) -> bool {
        if !fs::symlink_metadata(&self.program).is_ok_and(|file| file.is_file()) {
            return false;
        }
        match fs::read(&self.record) {
            Ok(record) => record == self.program.as_os_str().as_encoded_bytes(),
            Err(err) => {
                if err.kind() != io::ErrorKind::NotFound {
                    warn!(%err, "Could not read the record of the installed cresocli");
                }
                false
            }
        }
    }

    fn remember(&self) -> Result<(), UpdateError> {
        if let Some(folder) = self.record.parent() {
            fs::create_dir_all(folder)?;
        }
        Ok(fs::write(
            &self.record,
            self.program.as_os_str().as_encoded_bytes(),
        )?)
    }

    fn forget(&self) {
        if let Err(err) = fs::remove_file(&self.record)
            && err.kind() != io::ErrorKind::NotFound
        {
            warn!(%err, "Could not delete the record of the installed cresocli");
        }
    }
}

/// Creates `folder` and returns the folders that were missing, the innermost first.
fn create_folders(folder: &Path) -> Result<Vec<&Path>, UpdateError> {
    let missing: Vec<&Path> = folder.ancestors().take_while(|dir| !dir.exists()).collect();
    if let Err(err) = fs::create_dir_all(folder) {
        remove_folders(&missing);
        let existing = folder.ancestors().find(|dir| dir.exists());
        return Err(not_writable(err.into(), existing));
    }
    Ok(missing)
}

/// Removes folders [`create_folders`] made, unless something else is in them by now.
fn remove_folders(folders: &[&Path]) {
    for folder in folders {
        let _ = fs::remove_dir(folder);
    }
}

/// Whether a shell would start the file at `path`.
fn is_program(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

/// The version the program at `path` reports, if it is a `cresocli`.
fn version_of(path: &Path) -> Option<Version> {
    let output = read_output(Command::new(path).arg("--version"), VERSION_TIMEOUT)
        .inspect_err(
            |err| warn!(path = %path.display(), %err, "The installed cresocli does not start"),
        )
        .ok()?;
    let text = String::from_utf8_lossy(&output);
    Version::parse(text.trim().strip_prefix(PROGRAM)?.trim()).ok()
}

#[cfg(test)]
mod tests;
