//! The `cresocli` the app installs into a folder of the user, and any other one it finds.
//!
//! The app never overwrites, shadows, or removes a `cresocli` it did not install. A small record
//! names the file it installed and its content: only that one can be removed. `cresocli update`
//! renews the record together with the file ([`ManagedCli::apply_update`]).

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use creso_core::search_path;
use creso_core::tool_install::read_output;
#[cfg(any(windows, test))]
use creso_setup::{Registry, set_user_path};
use semver::Version;
use tracing::{info, warn};

use super::{apply_cli_update, cli_package, make_executable, put_program, replace};
use crate::UpdateError;
use crate::apply::not_writable;
use crate::checksum::Hasher;
use crate::release::{Package, Release, fetch_release};
use crate::verify::fetch_verified;

const PROGRAM: &str = if cfg!(windows) {
    "cresocli.exe"
} else {
    "cresocli"
};
/// The folder below the home folder, as in `docs/user/cli.md`. On Windows it is its own one, as
/// programs are installed there.
const FOLDER: &str = if cfg!(windows) {
    r"AppData\Local\Programs\cresocli"
} else {
    ".local/bin"
};
/// Longest `cresocli --version` may take. macOS checks a new program online first.
const VERSION_TIMEOUT: Duration = Duration::from_secs(15);

/// Where the app installs `cresocli`, and where it notes that it did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedCli {
    program: PathBuf,
    record: PathBuf,
    /// Exists when the app added the folder to the user's `PATH` on Windows.
    path_record: PathBuf,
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

/// How the folder of `cresocli` gets into the `PATH` of the user's terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathHint {
    /// The user adds a line to the settings of their shell.
    Line(PathLine),
    /// On Windows, `ManagedCli::add_to_path` does it.
    UserPath,
}

/// The line for the settings of the user's shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathLine {
    /// The settings file of the shell.
    pub file: &'static str,
    /// The line to add to it.
    pub line: &'static str,
    /// Whether the shell reads that file only when the user logs in.
    pub at_login: bool,
    /// Whether the folder is known to be missing; `false` when the shell could not be asked.
    pub certain: bool,
}

impl PathLine {
    fn for_shell(shell: &OsStr, certain: bool) -> Self {
        let export = r#"export PATH="$HOME/.local/bin:$PATH""#;
        let (file, line) = match Path::new(shell).file_name().and_then(OsStr::to_str) {
            Some("zsh") => ("~/.zshrc", export),
            // A terminal on macOS starts a login shell, which does not read ~/.bashrc.
            Some("bash") if cfg!(target_os = "macos") => ("~/.bash_profile", export),
            Some("bash") => ("~/.bashrc", export),
            Some("fish") => ("~/.config/fish/config.fish", "fish_add_path ~/.local/bin"),
            _ => ("~/.profile", export),
        };
        Self {
            file,
            line,
            at_login: file == "~/.profile" && !cfg!(target_os = "macos"),
            certain,
        }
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
        terminal: terminal_dirs,
    }
}

#[cfg(unix)]
use search_path::{terminal_dirs, terminal_shell};

/// Terminals opened from now on have the `PATH` of the registry, whatever this program was started
/// with.
#[cfg(windows)]
#[expect(clippy::unnecessary_wraps, reason = "a shell may not answer")]
fn terminal_dirs() -> Option<Vec<PathBuf>> {
    Some(search_path::registry_dirs())
}

/// Every shell of Windows has the same `PATH`.
#[cfg(windows)]
const fn terminal_shell() -> std::ffi::OsString {
    std::ffi::OsString::new()
}

impl ManagedCli {
    /// The `cresocli` below the home folder `home`, with its record in the folder `state`.
    #[must_use]
    pub fn new(home: &Path, state: &Path) -> Self {
        Self {
            program: home.join(FOLDER).join(PROGRAM),
            record: state.join("installed-cresocli"),
            path_record: state.join("installed-cresocli-path"),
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
        if cfg!(windows) {
            replace::clean_replaced(&self.program);
        }
        self.look_in(&folders(), &terminal_shell())
    }

    fn look_in(
        &self,
        folders: &Folders<impl Fn() -> Option<Vec<PathBuf>>>,
        shell: &OsStr,
    ) -> CliReport {
        // Whether the shell answered matters when something is installed ([`Self::install`]).
        let (Some(path), _) = self.find(folders) else {
            return CliReport::default();
        };
        let in_folder = path == self.program;
        let path_hint = in_folder
            .then(|| self.terminal_finds_it(folders))
            .filter(|finds| *finds != Some(true))
            .map(|finds| {
                if cfg!(windows) {
                    PathHint::UserPath
                } else {
                    PathHint::Line(PathLine::for_shell(shell, finds.is_some()))
                }
            });
        CliReport {
            cli: Some(FoundCli {
                version: version_of(&path),
                by_app: in_folder && self.is_ours(),
                path,
            }),
            path_hint,
        }
    }

    /// The installed `cresocli`, and whether every folder is known in which one could be. Anything
    /// at the place of the app's own one counts, whether it can be started or not.
    fn find(
        &self,
        folders: &Folders<impl Fn() -> Option<Vec<PathBuf>>>,
    ) -> (Option<PathBuf>, bool) {
        match fs::symlink_metadata(&self.program) {
            // The user deleted it: a file that appears there later is not the app's.
            Err(err) if err.kind() == io::ErrorKind::NotFound => self.forget(),
            Err(err) if err.kind() == io::ErrorKind::NotADirectory => {}
            _ => return (Some(self.program.clone()), true),
        }
        let first_in = |dirs: &[PathBuf]| {
            dirs.iter()
                .map(|dir| dir.join(PROGRAM))
                .find(|path| path.is_absolute() && is_program(path))
        };
        if let Some(path) = first_in(&folders.known).or_else(|| first_in(&folders.process)) {
            return (Some(path), true);
        }
        let terminal = (folders.terminal)();
        (terminal.as_deref().and_then(first_in), terminal.is_some())
    }

    /// Whether the user's terminal looks in the app's folder; `None` when that is not known.
    fn terminal_finds_it(
        &self,
        folders: &Folders<impl Fn() -> Option<Vec<PathBuf>>>,
    ) -> Option<bool> {
        let folder = self.program.parent();
        let lists = |dirs: &[PathBuf]| {
            dirs.iter()
                .any(|dir| folder.is_some_and(|folder| is_same_folder(dir, folder)))
        };
        // On Windows, the entry may have been removed since this program started.
        if !cfg!(windows) && lists(&folders.process) {
            return Some(true);
        }
        (folders.terminal)().map(|dirs| lists(&dirs))
    }

    /// Downloads the `cresocli` of the release `version`, checks it, and installs it. Blocking.
    ///
    /// `anyway` installs even if the user's shell does not say where else one could be.
    ///
    /// # Errors
    /// [`UpdateError::CliExists`] when there is one already, [`UpdateError::PathUnknown`] when
    /// that cannot be ruled out (unless `anyway`), [`UpdateError::NoPackage`] when the
    /// release has none for this computer, and when a step fails. Nothing is changed then.
    pub fn install(&self, version: &Version, anyway: bool) -> Result<(), UpdateError> {
        let installed =
            self.install_with(&folders(), version, anyway, fetch_release, fetch_verified);
        // The folder may be new.
        search_path::invalidate();
        installed.inspect(|()| info!(%version, "Installed cresocli"))
    }

    fn install_with(
        &self,
        folders: &Folders<impl Fn() -> Option<Vec<PathBuf>>>,
        version: &Version,
        anyway: bool,
        release: impl FnOnce(&Version) -> Result<Release, UpdateError>,
        fetch: impl FnOnce(&Package, &Path) -> Result<(), UpdateError>,
    ) -> Result<(), UpdateError> {
        match self.find(folders) {
            (Some(path), _) => return Err(UpdateError::CliExists(path)),
            (None, false) if !anyway => return Err(UpdateError::PathUnknown),
            _ => {}
        }
        let package = cli_package(&release(version)?).ok_or(UpdateError::NoPackage)?;
        let folder = self.program.parent().unwrap_or_else(|| Path::new("/"));
        let new_folders = create_folders(folder)?;
        let result = put_program(&package, version, &self.program, fetch, |new| {
            place_new(new, &self.program)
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

    /// [`apply_cli_update`] for `cresocli update`: a program the app installed stays the app's.
    ///
    /// # Errors
    /// As [`apply_cli_update`].
    pub fn apply_update(
        &self,
        package: &Package,
        version: &Version,
        program: &Path,
    ) -> Result<(), UpdateError> {
        self.keep_ours(program, || apply_cli_update(package, version, program))
    }

    /// Runs `change`, which replaces `program`, and renews the record if that is the app's file.
    fn keep_ours(
        &self,
        program: &Path,
        change: impl FnOnce() -> Result<(), UpdateError>,
    ) -> Result<(), UpdateError> {
        let same = self.program.canonicalize().is_ok_and(|own| own == program);
        let ours = same && self.is_ours();
        change()?;
        if ours && let Err(err) = self.remember() {
            // The update itself worked. The app just no longer offers to remove the program.
            warn!(%err, "Could not renew the record of the installed cresocli");
        }
        Ok(())
    }

    /// Removes the `cresocli` the app installed, and nothing else. `false` when there is none, or
    /// when the file there is not the app's. Blocking.
    ///
    /// # Errors
    /// When the file cannot be deleted.
    pub fn remove(&self) -> Result<bool, UpdateError> {
        let ours = self.is_ours();
        if ours {
            // While this fails, everything stays and the user can try again.
            #[cfg(windows)]
            self.remove_with(|| self.remove_from_path())?;
            #[cfg(not(windows))]
            fs::remove_file(&self.program)
                .map_err(|err| not_writable(err.into(), self.program.parent()))?;
            self.forget();
            info!("Removed cresocli");
        }
        Ok(ours)
    }

    /// Removes the program, which may still run in a terminal or as the chat manager, and its
    /// entry in the `PATH`: both or neither.
    #[cfg(any(windows, test))]
    fn remove_with(
        &self,
        remove_from_path: impl FnOnce() -> Result<(), UpdateError>,
    ) -> Result<(), UpdateError> {
        let old = replace::move_aside(&self.program)
            .map_err(|err| not_writable(err.into(), self.program.parent()))?;
        remove_from_path().inspect_err(|_| {
            if let Err(err) = creso_core::sharing::rename(&old, &self.program) {
                warn!(%err, old = %old.display(), "Could not put cresocli back");
            }
        })?;
        replace::clean_replaced(&self.program);
        remove_folders(self.program.parent().as_slice());
        Ok(())
    }

    /// Adds the app's folder to the `PATH` of the user on Windows, for terminals opened from now
    /// on. [`Self::remove`] takes it out again. Blocking.
    ///
    /// # Errors
    /// When the registry cannot be read or written.
    #[cfg(windows)]
    pub fn add_to_path(&self) -> Result<(), UpdateError> {
        self.add_to_path_in(&mut creso_setup::UserRegistry)?;
        search_path::invalidate();
        Ok(())
    }

    #[cfg(any(windows, test))]
    fn add_to_path_in(&self, registry: &mut dyn Registry) -> Result<(), UpdateError> {
        let folder = self.program.parent().unwrap_or_else(|| Path::new(""));
        // The note first: an entry without it would stay for ever.
        let was_noted = self.path_record.exists();
        if let Some(folder) = self.path_record.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&self.path_record, "")?;
        let added = set_user_path(registry, folder, true).map_err(registry_error);
        if !was_noted && !matches!(added, Ok(true)) {
            // The user has it there already, and it is theirs.
            delete_record(&self.path_record);
        }
        added.map(drop)
    }

    /// Takes the folder out of the `PATH`, if [`Self::add_to_path`] put it there.
    #[cfg(windows)]
    fn remove_from_path(&self) -> Result<(), UpdateError> {
        self.remove_from_path_in(&mut creso_setup::UserRegistry)?;
        search_path::invalidate();
        Ok(())
    }

    #[cfg(any(windows, test))]
    fn remove_from_path_in(&self, registry: &mut dyn Registry) -> Result<(), UpdateError> {
        if self.path_record.exists() {
            let folder = self.program.parent().unwrap_or_else(|| Path::new(""));
            set_user_path(registry, folder, false).map_err(registry_error)?;
            delete_record(&self.path_record);
        }
        Ok(())
    }

    /// Whether the app installed the file that is there now.
    fn is_ours(&self) -> bool {
        if !fs::symlink_metadata(&self.program).is_ok_and(|file| file.is_file()) {
            return false;
        }
        let record = match fs::read(&self.record) {
            Ok(record) => record,
            Err(err) => {
                if err.kind() != io::ErrorKind::NotFound {
                    warn!(%err, "Could not read the record of the installed cresocli");
                }
                return false;
            }
        };
        match self.describe() {
            Ok(now) => now == record,
            Err(err) => {
                warn!(%err, "Could not read the installed cresocli");
                false
            }
        }
    }

    /// What the record says about the file: its checksum and its path.
    fn describe(&self) -> io::Result<Vec<u8>> {
        let mut hasher = Hasher::default();
        hasher.update(&fs::read(&self.program)?);
        let mut text = hasher.finish().to_vec();
        text.extend_from_slice(self.program.as_os_str().as_encoded_bytes());
        Ok(text)
    }

    fn remember(&self) -> Result<(), UpdateError> {
        if let Some(folder) = self.record.parent() {
            fs::create_dir_all(folder)?;
        }
        Ok(fs::write(&self.record, self.describe()?)?)
    }

    fn forget(&self) {
        delete_record(&self.record);
    }
}

fn delete_record(record: &Path) {
    if let Err(err) = fs::remove_file(record)
        && err.kind() != io::ErrorKind::NotFound
    {
        warn!(%err, "Could not delete the record of the installed cresocli");
    }
}

#[cfg(any(windows, test))]
#[expect(clippy::needless_pass_by_value, reason = "for `map_err`")]
fn registry_error(err: creso_setup::SetupError) -> UpdateError {
    UpdateError::Io(io::Error::other(err.to_string()))
}

/// Windows does not tell upper and lower case apart in paths.
fn is_same_folder(one: &Path, other: &Path) -> bool {
    let parts = |path: &Path| -> Vec<_> {
        let parts = path.components();
        parts
            .map(|part| part.as_os_str().to_ascii_lowercase())
            .collect()
    };
    one == other || (cfg!(windows) && parts(one) == parts(other))
}

/// Puts the file `new` at `place`. Unlike a rename, this never replaces what appeared there in the
/// meantime.
fn place_new(new: &Path, place: &Path) -> io::Result<()> {
    match fs::hard_link(new, place) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => copy_new(new, place),
        linked => linked,
    }
}

/// [`place_new`] for file systems without hard links.
fn copy_new(new: &Path, place: &Path) -> io::Result<()> {
    let mut source = fs::File::open(new)?;
    let mut target = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(place)?;
    io::copy(&mut source, &mut target)
        .and_then(|_| make_executable(place))
        .and_then(|()| target.sync_all())
        .inspect_err(|_| {
            let _ = fs::remove_file(place);
        })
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
    #[cfg(unix)]
    let may_start = |file: &fs::Metadata| {
        std::os::unix::fs::PermissionsExt::mode(&file.permissions()) & 0o111 != 0
    };
    // Its name says so.
    #[cfg(not(unix))]
    let may_start = |_: &fs::Metadata| true;
    fs::metadata(path).is_ok_and(|file| file.is_file() && may_start(&file))
}

/// The version the program at `path` reports, if it is a `cresocli`.
fn version_of(path: &Path) -> Option<Version> {
    let output = read_output(Command::new(path).arg("--version"), VERSION_TIMEOUT)
        .inspect_err(
            |err| warn!(path = %path.display(), %err, "The installed cresocli does not start"),
        )
        .ok()?;
    let text = String::from_utf8_lossy(&output);
    Version::parse(text.trim().strip_prefix("cresocli")?.trim()).ok()
}

#[cfg(all(test, unix))]
mod tests;
