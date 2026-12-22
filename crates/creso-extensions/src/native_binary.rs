//! Native extension executables, extracted into a private directory under the user's cache.
//!
//! The system temp directory is neither guaranteed to allow execution (`/tmp` mounted `noexec`)
//! nor stable (`systemd-tmpfiles` and macOS clean it while the app runs). Executables therefore
//! go to `<cache>/cresoedit/extension-bin` (mode `0700`). They are extracted on first use, and
//! when one has disappeared or lost its permissions, it is extracted again once to the same path.
//!
//! Every extracted file is held open with a shared lock. The first extraction in a process sweeps
//! the directory and deletes only files nobody holds a lock on (and that are not brand new), so
//! leftovers from a crash go away while a second running instance keeps its executables.

#[cfg(all(test, unix))]
mod tests;

use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use crate::ExtensionError;
use crate::addons::{AddonError, AddonManifest};

/// Name of the directory under `<cache>/cresoedit`.
const DIRECTORY: &str = "extension-bin";
/// Prefix of an extracted executable.
const PREFIX: &str = "ext-";
/// Prefix of a replacement that is renamed over an executable once written.
const REPAIR_PREFIX: &str = ".repair-";
/// Files younger than this are never swept: another instance may be about to lock them.
const SWEEP_MIN_AGE: Duration = Duration::from_secs(60);

/// The user's extraction directory, prepared and swept by the first extraction of the process.
static USER_DIRECTORY: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Replaces `<cache>/cresoedit/extension-bin` for integration tests (feature `test-support`).
#[cfg(feature = "test-support")]
static DIRECTORY_OVERRIDE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Extracts the native extension executables of this process into `directory` (tests).
///
/// Used instead of `<cache>/cresoedit/extension-bin`, so tests leave the user's cache alone. Only
/// the first call counts, and only when it comes before the first extraction. Returns whether
/// `directory` is the directory in use.
#[cfg(feature = "test-support")]
pub fn extract_executables_into(directory: &Path) -> bool {
    let chosen = DIRECTORY_OVERRIDE.get_or_init(|| directory.to_owned());
    let used = USER_DIRECTORY
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    chosen == directory && used.as_deref().is_none_or(|used| used == directory)
}

/// `<cache>/cresoedit/extension-bin`, or the test override.
fn default_directory() -> io::Result<PathBuf> {
    #[cfg(feature = "test-support")]
    if let Some(directory) = DIRECTORY_OVERRIDE.get() {
        return Ok(directory.clone());
    }
    Ok(creso_core::paths::cache_base()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "No cache directory is available for extension executables",
            )
        })?
        .join("cresoedit")
        .join(DIRECTORY))
}

/// Where the executable bytes come from.
#[derive(Debug)]
pub(crate) enum Source {
    /// An installed package, read again for every extraction. Extraction fails when the
    /// package no longer has the manifest it was loaded with.
    Archive {
        path: PathBuf,
        manifest: Box<AddonManifest>,
    },
    /// Executable bytes already in memory.
    Bytes(Arc<[u8]>),
    /// The `cargo build` output of a development folder, run in place and never extracted.
    Development(PathBuf),
}

impl Source {
    fn bytes(&self) -> Result<Cow<'_, [u8]>, ExtensionError> {
        match self {
            Self::Bytes(bytes) => Ok(Cow::Borrowed(bytes)),
            Self::Archive { path, manifest } => crate::addons::native_executable(path, manifest)
                .map(Cow::Owned)
                .map_err(addon_error),
            Self::Development(path) => Err(missing_build(path)),
        }
    }
}

/// The development executable at `path` is missing.
fn missing_build(path: &Path) -> ExtensionError {
    ExtensionError::Provider(format!(
        "{} does not exist. Run `cargo build` in the extension folder",
        path.display()
    ))
}

fn addon_error(error: AddonError) -> ExtensionError {
    match error {
        AddonError::Io(error) => ExtensionError::Io(error),
        other => ExtensionError::Provider(format!("Reinstall the extension: {other}")),
    }
}

#[derive(Debug)]
enum Location {
    /// `<cache>/cresoedit/extension-bin`.
    User,
    /// A fixed directory (tests).
    #[cfg(all(test, unix))]
    Fixed(PathBuf),
}

impl Location {
    fn directory(&self) -> io::Result<PathBuf> {
        match self {
            Self::User => user_directory(),
            #[cfg(all(test, unix))]
            Self::Fixed(directory) => {
                prepare_directory(directory)?;
                Ok(directory.clone())
            }
        }
    }
}

/// One extracted file; deleted when dropped.
#[derive(Debug)]
struct Extracted {
    path: PathBuf,
    /// Read-only handle with a shared lock, so other instances' sweeps leave the file alone.
    lock: Option<File>,
}

impl Drop for Extracted {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::debug!(path = %self.path.display(), %error, "could not delete an extension executable");
        }
    }
}

#[derive(Debug, Default)]
struct State {
    extracted: Option<Extracted>,
    /// Bumped on every repair, so threads that failed at the same time repair only once.
    generation: u64,
}

/// A native extension executable that is extracted on first use and repaired once per failure.
#[derive(Debug)]
pub(crate) struct NativeBinary {
    source: Source,
    location: Location,
    state: Mutex<State>,
    /// Extension id whose log receives this executable's stderr and failures.
    log: Option<Arc<str>>,
}

impl NativeBinary {
    pub(crate) fn new(source: Source) -> Self {
        Self::with_location(source, Location::User)
    }

    #[cfg(all(test, unix))]
    fn in_directory(source: Source, directory: PathBuf) -> Self {
        Self::with_location(source, Location::Fixed(directory))
    }

    fn with_location(source: Source, location: Location) -> Self {
        Self {
            source,
            location,
            state: Mutex::new(State::default()),
            log: None,
        }
    }

    /// Records stderr and failures in the log of extension `id` ([`crate::logs`]).
    pub(crate) fn with_log(mut self, id: &str) -> Self {
        self.log = Some(id.into());
        self
    }

    /// The extension id whose log this executable writes to.
    pub(crate) fn log_id(&self) -> Option<&str> {
        self.log.as_deref()
    }

    /// Records a failed request in the extension's log, if it has one.
    pub(crate) fn record_error(&self, error: &ExtensionError) {
        if let Some(id) = self.log_id() {
            crate::logs::record_error(id, error);
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The path of the executable, extracting it on first use.
    pub(crate) fn path(&self) -> Result<PathBuf, ExtensionError> {
        if let Source::Development(path) = &self.source {
            return if path.is_file() {
                Ok(path.clone())
            } else {
                Err(missing_build(path))
            };
        }
        let mut state = self.state();
        if let Some(extracted) = &state.extracted {
            return Ok(extracted.path.clone());
        }
        let bytes = self.source.bytes()?;
        let extracted = extract(&self.location.directory()?, &bytes)?;
        let path = extracted.path.clone();
        state.extracted = Some(extracted);
        Ok(path)
    }

    /// A command for the executable, extracting it on first use.
    pub(crate) fn command(&self) -> Result<Command, ExtensionError> {
        Ok(Command::new(self.path()?))
    }

    /// Spawns `command` (from [`Self::command`]). When the executable was deleted or lost its
    /// execute permission, it is extracted again to the same path and the spawn is tried once
    /// more. An intact file that still cannot run (a `noexec` cache) is not extracted again.
    pub(crate) fn spawn(&self, command: &mut Command) -> Result<Child, ExtensionError> {
        let generation = self.state().generation;
        let program = PathBuf::from(command.get_program());
        let error = match crate::spawn::spawn_retrying_busy(command) {
            Err(error) if needs_repair(&error, &program) => {
                tracing::warn!(%error, "extension executable is missing or not executable; extracting it again");
                self.repair(generation)?;
                match crate::spawn::spawn_retrying_busy(command) {
                    Err(error) => error,
                    child => return Ok(child?),
                }
            }
            Err(error) if is_start_error(&error) => error,
            result => return Ok(result?),
        };
        Err(ExtensionError::Io(io::Error::new(
            error.kind(),
            format!(
                "Could not start the extension at {}: {error}",
                program.display()
            ),
        )))
    }

    /// Writes the executable again unless another thread did since `seen`.
    fn repair(&self, seen: u64) -> Result<(), ExtensionError> {
        if let Source::Development(path) = &self.source {
            // Never written by the editor: only a new build or the right permissions help.
            if path.is_file() {
                return Err(ExtensionError::Provider(format!(
                    "{} cannot be run. Check that it is executable and not on a noexec mount",
                    path.display()
                )));
            }
            return Err(missing_build(path));
        }
        let mut state = self.state();
        if state.generation != seen {
            return Ok(());
        }
        let bytes = self.source.bytes()?;
        let directory = self.location.directory()?;
        match state.extracted.as_mut() {
            Some(extracted) => {
                extracted.lock = replace(&directory, &extracted.path, &bytes)?;
            }
            None => state.extracted = Some(extract(&directory, &bytes)?),
        }
        state.generation = state.generation.wrapping_add(1);
        Ok(())
    }
}

/// `ENOENT` or `EACCES`, the errors of a missing or non-executable program.
fn is_start_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
    )
}

/// A start error caused by the extracted file itself: it is gone, unreadable, or no longer
/// executable. Only then can a fresh copy help.
fn needs_repair(error: &io::Error, program: &Path) -> bool {
    if !is_start_error(error) {
        return false;
    }
    let Ok(metadata) = fs::metadata(program) else {
        return true;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        !metadata.is_file() || metadata.permissions().mode() & 0o100 == 0
    }
    #[cfg(not(unix))]
    {
        !metadata.is_file()
    }
}

/// Prepares and sweeps the user's directory once per process.
fn user_directory() -> io::Result<PathBuf> {
    let mut slot = USER_DIRECTORY
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(directory) = slot.as_ref() {
        prepare_directory(directory)?;
        return Ok(directory.clone());
    }
    let directory = default_directory()?;
    prepare_directory(&directory)?;
    sweep(&directory);
    *slot = Some(directory.clone());
    Ok(directory)
}

/// Creates `directory` if needed and restricts it to the user (`0700`).
fn prepare_directory(directory: &Path) -> io::Result<()> {
    if let Some(parent) = directory.parent() {
        fs::create_dir_all(parent)?;
    }
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let mut builder = builder;
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    match builder.create(directory) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    let metadata = fs::symlink_metadata(directory)?;
    if !metadata.is_dir() {
        return Err(io::Error::other(format!(
            "{} is not a directory",
            directory.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if metadata.permissions().mode() & 0o777 != 0o700 {
            fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

/// Deletes every entry nobody holds a lock on: leftovers of processes that did not exit cleanly.
/// Files younger than [`SWEEP_MIN_AGE`] stay, since their owner may not have locked them yet.
fn sweep(directory: &Path) {
    let now = SystemTime::now();
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let removed = match entry.file_type() {
            Ok(kind) if kind.is_dir() => fs::remove_dir_all(&path),
            Ok(kind) if kind.is_file() => {
                // Held until the file is gone, so nobody locks it in between.
                let Ok(file) = File::open(&path) else {
                    continue;
                };
                let young = file
                    .metadata()
                    .and_then(|metadata| metadata.modified())
                    .is_ok_and(|modified| {
                        now.duration_since(modified)
                            .map_or(true, |age| age < SWEEP_MIN_AGE)
                    });
                if young || file.try_lock().is_err() {
                    continue;
                }
                fs::remove_file(&path)
            }
            Ok(_) => fs::remove_file(&path),
            Err(_) => continue,
        };
        if let Err(error) = removed {
            tracing::debug!(path = %path.display(), %error, "could not delete a stale extension executable");
        }
    }
}

/// Writes `bytes` as a new user-only executable in `directory`.
fn extract(directory: &Path, bytes: &[u8]) -> io::Result<Extracted> {
    let (path, lock) = write_executable(directory, PREFIX, bytes)?;
    Ok(Extracted { path, lock })
}

/// Writes `bytes` next to `target` and renames the copy over it, so `target` keeps its path.
fn replace(directory: &Path, target: &Path, bytes: &[u8]) -> io::Result<Option<File>> {
    let (path, lock) = write_executable(directory, REPAIR_PREFIX, bytes)?;
    if let Err(error) = creso_core::sharing::rename(&path, target) {
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    Ok(lock)
}

/// Creates a file with a random name, writes `bytes`, and closes the write handle (Linux does not
/// execute files that are open for writing). Returns the path and a read handle holding a shared
/// lock; file systems without locks get no lock. Until the lock is taken, the sweep's minimum age
/// protects the new file.
fn write_executable(
    directory: &Path,
    prefix: &str,
    bytes: &[u8],
) -> io::Result<(PathBuf, Option<File>)> {
    let mut file = tempfile::Builder::new()
        .prefix(prefix)
        .suffix(std::env::consts::EXE_SUFFIX)
        .tempfile_in(directory)?;
    file.write_all(bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o700))?;
    }
    let path = file.into_temp_path().keep().map_err(|error| error.error)?;
    let lock = File::open(&path)
        .and_then(|lock| {
            lock.lock_shared()?;
            Ok(lock)
        })
        .inspect_err(|error| tracing::debug!(%error, "could not lock an extension executable"))
        .ok();
    Ok((path, lock))
}
