//! Installing and upgrading. The new version is unpacked next to the install folder first and
//! swapped in by renaming folders, so a failure at any step leaves the previous install working.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::files::{
    IN_USE_ATTEMPTS, IN_USE_PAUSE, empty_folders, is_in_use, is_missing_or_empty,
    move_empty_folder, move_file, remove_empty_folders, walk,
};
use crate::integration::{self, Changes, Integrations};
use crate::leftovers::{self, discard_staging, remove_recorded};
use crate::{
    APP_EXE, APP_FOLDER, Locations, MANIFEST_NAME, Manifest, Payload, Registry, SetupError, Shell,
    UNINSTALLER,
};

#[cfg(test)]
mod tests;

/// What to install and how.
#[derive(Debug, Clone)]
pub struct InstallOptions {
    /// Where everything goes.
    pub locations: Locations,
    /// Version of the package (the setup program's own version).
    pub version: String,
    /// Explorer menu entries; `None` keeps the previous install's choice (off for a new install).
    pub explorer: Option<bool>,
    /// `bin` in the user's `PATH`; `None` keeps the previous choice (off for a new install).
    pub path: Option<bool>,
    /// Installs over a newer version.
    pub allow_downgrade: bool,
}

/// What an install did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The version now installed.
    pub version: String,
    /// The version it replaced, if any.
    pub previous: Option<String>,
    /// The integrations now registered.
    pub integrations: Integrations,
    /// Files in the old install folder that setup did not put there; they moved to the new one.
    pub kept: Vec<String>,
    /// Files that stayed behind in a backup folder (setup could not move or delete them).
    pub left_behind: Vec<PathBuf>,
}

/// The lock next to the install folder: a file locked by the system, so the lock ends with the
/// process even when setup is killed. The file is removed when setup ends.
pub(crate) struct Lock {
    path: PathBuf,
    file: Option<fs::File>,
}

impl Lock {
    /// Takes the lock for `locations`; uninstall shares it.
    pub(crate) fn take(locations: &Locations) -> Result<Self, SetupError> {
        let parent = locations.parent();
        fs::create_dir_all(&parent)
            .map_err(|err| SetupError::io("Could not create", &parent, err))?;
        let path = parent.join(format!("{APP_FOLDER}.setup.lock"));
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|err| match err.raw_os_error() {
                // Another setup holds the file open while it removes it.
                Some(SHARING_VIOLATION | ACCESS_DENIED) if cfg!(windows) => {
                    SetupError::Busy(path.clone())
                }
                _ => SetupError::io("Could not create", &path, err),
            })?;
        match file.try_lock() {
            Ok(()) => Ok(Self {
                path,
                file: Some(file),
            }),
            Err(fs::TryLockError::WouldBlock) => Err(SetupError::Busy(path)),
            Err(fs::TryLockError::Error(err)) => Err(SetupError::io("Could not lock", &path, err)),
        }
    }
}

/// `ERROR_ACCESS_DENIED`: Windows' answer for a file that is being deleted.
const ACCESS_DENIED: i32 = 5;
/// `ERROR_SHARING_VIOLATION`.
const SHARING_VIOLATION: i32 = 32;

impl Drop for Lock {
    fn drop(&mut self) {
        // Removed while still locked, then closed: a setup that opens the file in between finds
        // it locked or being deleted and waits. If the removal fails the file stays; a file
        // nobody holds locked blocks no one.
        let _ = fs::remove_file(&self.path);
        drop(self.file.take());
    }
}

/// A folder name next to the install folder that no other run uses.
fn unique_sibling(locations: &Locations, kind: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    locations.parent().join(format!(
        "{APP_FOLDER}.setup-{kind}-{}-{nanos}",
        std::process::id()
    ))
}

/// Whether `offered` would replace a newer `installed` version.
fn is_downgrade(installed: &str, offered: &str) -> bool {
    match (
        semver::Version::parse(installed),
        semver::Version::parse(offered),
    ) {
        (Ok(installed), Ok(offered)) => offered < installed,
        _ => false,
    }
}

/// Installs the package, or upgrades the install in `options.locations`.
///
/// # Errors
///
/// Fails without changing the previous install when it is foreign, newer, in use, or the package
/// is damaged; [`SetupError::RolledBack`] when a later step failed and everything was restored,
/// and [`SetupError::RollbackIncomplete`] when restoring did not fully work (it names what is
/// where).
pub fn install(
    payload: &mut Payload,
    options: &InstallOptions,
    registry: &mut dyn Registry,
    shell: &dyn Shell,
) -> Result<Installed, SetupError> {
    let locations = &options.locations;
    let _lock = Lock::take(locations)?;
    leftovers::remove_staging(locations, shell);
    let install_dir = &locations.install_dir;
    let old = check_existing(install_dir, options)?;
    if let Some(old) = &old {
        for name in &old.files {
            let path = install_dir.join(name);
            if shell.in_use(&path) {
                return Err(SetupError::InUse(path));
            }
        }
    }
    let wanted = Integrations {
        explorer: options
            .explorer
            .unwrap_or_else(|| old.as_ref().is_some_and(|old| old.explorer)),
        path: options
            .path
            .unwrap_or_else(|| old.as_ref().is_some_and(|old| old.path)),
    };
    let staging = unique_sibling(locations, "new");
    let manifest = match stage(payload, &staging, &options.version, wanted) {
        Ok(manifest) => manifest,
        Err(err) => {
            discard_staging(&staging);
            return Err(err);
        }
    };
    let backup = swap_in(locations, &staging, old.is_some())?;
    let mut run = Run {
        locations,
        backup: backup.as_deref(),
        manifest: &manifest,
        kept: Vec::new(),
        changes: Changes::default(),
        // Taken before any step can fail, so a rollback never removes a shortcut it found.
        shortcut_before: fs::read(locations.shortcut()).ok(),
    };
    if let Err(cause) = run.finish(registry, shell, old.as_ref(), options, wanted) {
        return Err(run.roll_back(registry, cause));
    }
    let mut left_behind = match (&backup, &old) {
        (Some(backup), Some(old)) => clean_backup(backup, old, &run.kept),
        _ => Vec::new(),
    };
    let mut kept = run.kept;
    leftovers::remove_replaced(locations, shell, backup.as_deref(), |folder, record| {
        let mut moved = Vec::new();
        // The install is done; a file that cannot be moved now leaves the folder to the next run.
        match move_user_files(folder, install_dir, record, &mut moved) {
            Ok(()) => left_behind.extend(clean_backup(folder, record, &moved)),
            Err(err) => tracing::warn!("{err}"),
        }
        kept.append(&mut moved);
    });
    Ok(Installed {
        version: options.version.clone(),
        previous: old.map(|old| old.version),
        integrations: wanted,
        kept,
        left_behind,
    })
}

/// The steps after the new files are in place, and how to undo them.
struct Run<'a> {
    locations: &'a Locations,
    backup: Option<&'a Path>,
    manifest: &'a Manifest,
    /// User files (and empty folders, ending in `/`) moved from the backup into the install.
    kept: Vec<String>,
    changes: Changes,
    /// The Start menu shortcut as it was, if there was one.
    shortcut_before: Option<Vec<u8>>,
}

impl Run<'_> {
    fn finish(
        &mut self,
        registry: &mut dyn Registry,
        shell: &dyn Shell,
        old: Option<&Manifest>,
        options: &InstallOptions,
        wanted: Integrations,
    ) -> Result<(), SetupError> {
        let install_dir = &self.locations.install_dir;
        if let (Some(backup), Some(old)) = (self.backup, old) {
            move_user_files(backup, install_dir, old, &mut self.kept)?;
        }
        integration::register_uninstall(
            registry,
            &mut self.changes,
            install_dir,
            &options.version,
        )?;
        integration::apply(registry, &mut self.changes, install_dir, wanted)?;
        let shortcut = self.locations.shortcut();
        let start_in = crate::shell::user_start_folder(install_dir);
        shell.create_shortcut(&shortcut, &install_dir.join(APP_EXE), &start_in)
    }

    /// Puts the registry, the shortcut, and the previous install folder back. The new install is
    /// renamed aside as a whole (that works even while one of its programs runs) before the
    /// backup returns, so a file that cannot be deleted never blocks the restore.
    fn roll_back(self, registry: &mut dyn Registry, cause: SetupError) -> SetupError {
        let mut problems = Vec::new();
        if let Err(err) = self.changes.restore(registry) {
            problems.push(format!("the registry: {err}"));
        }
        let shortcut = self.locations.shortcut();
        if let Err(err) = restore_file(&shortcut, self.shortcut_before.as_deref()) {
            problems.push(format!("the shortcut {}: {err}", shortcut.display()));
        }
        let install_dir = &self.locations.install_dir;
        let failed_dir = unique_sibling(self.locations, "failed");
        if let Err(err) = rename_folder(install_dir, &failed_dir) {
            problems.push(format!(
                "the new files stay in {} ({err}); the previous version is in {}",
                install_dir.display(),
                self.backup
                    .map_or_else(|| "no other folder".into(), |b| b.display().to_string())
            ));
        } else {
            if let Some(backup) = self.backup {
                for name in &self.kept {
                    let moved = name.strip_suffix('/').map_or_else(
                        || move_file(&failed_dir, backup, name).map(drop),
                        |folder| move_empty_folder(&failed_dir, backup, folder),
                    );
                    if let Err(err) = moved {
                        problems.push(format!(
                            "your file {name} stays in {} ({err})",
                            failed_dir.display()
                        ));
                    }
                }
                if let Err(err) = rename_folder(backup, install_dir) {
                    problems.push(format!(
                        "the previous version stays in {} ({err})",
                        backup.display()
                    ));
                }
            }
            if !remove_recorded(&failed_dir, &self.manifest.files).is_empty() {
                tracing::warn!(
                    "parts of the new version stay in {}; delete that folder by hand",
                    failed_dir.display()
                );
            }
        }
        if problems.is_empty() {
            SetupError::RolledBack(Box::new(cause))
        } else {
            SetupError::RollbackIncomplete {
                cause: Box::new(cause),
                detail: problems.join("; "),
            }
        }
    }
}

/// Writes `before` back to `path`, or removes `path` when there was nothing.
fn restore_file(path: &Path, before: Option<&[u8]>) -> io::Result<()> {
    before.map_or_else(
        || match fs::remove_file(path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        },
        |bytes| fs::write(path, bytes),
    )
}

/// Deletes the old version's files from the backup, and the folders that the moved user files
/// left empty. Returns what stays there: files setup could not delete and anything it did not
/// expect, or the folder itself when it cannot be read.
fn clean_backup(backup: &Path, old: &Manifest, kept: &[String]) -> Vec<PathBuf> {
    // Moved names are gone already; listing them only clears the folders on their way.
    let mut left = remove_recorded(backup, &[old.files.as_slice(), kept].concat());
    if fs::symlink_metadata(backup).is_ok() {
        match walk(backup) {
            Ok(names) if !names.is_empty() => {
                // The record stays with files that could not be deleted, for the next run.
                let kept_record = !left.is_empty();
                for name in names {
                    if kept_record && name == MANIFEST_NAME {
                        continue;
                    }
                    let path = backup.join(name);
                    if !left.contains(&path) {
                        left.push(path);
                    }
                }
            }
            _ => left.push(backup.to_path_buf()),
        }
    }
    left
}

/// Reads the install record and refuses folders setup does not own and downgrades.
fn check_existing(
    install_dir: &Path,
    options: &InstallOptions,
) -> Result<Option<Manifest>, SetupError> {
    let meta = fs::symlink_metadata(install_dir);
    if meta
        .as_ref()
        .is_ok_and(|meta| meta.file_type().is_symlink() || !meta.is_dir())
    {
        return Err(SetupError::Foreign(install_dir.to_path_buf()));
    }
    let old = Manifest::read(install_dir)?;
    match &old {
        None => {
            let empty = is_missing_or_empty(install_dir)
                .map_err(|err| SetupError::io("Could not read", install_dir, err))?;
            if !empty {
                return Err(SetupError::Foreign(install_dir.to_path_buf()));
            }
        }
        Some(old) if !options.allow_downgrade && is_downgrade(&old.version, &options.version) => {
            return Err(SetupError::Downgrade {
                installed: old.version.clone(),
                offered: options.version.clone(),
            });
        }
        Some(_) => {}
    }
    Ok(old)
}

/// Unpacks the package, the uninstaller, and the record into the new folder `staging`.
fn stage(
    payload: &mut Payload,
    staging: &Path,
    version: &str,
    wanted: Integrations,
) -> Result<Manifest, SetupError> {
    fs::create_dir(staging).map_err(|err| SetupError::io("Could not create", staging, err))?;
    let entries = payload.entries()?;
    let mut files = Vec::with_capacity(entries.len() + 2);
    for entry in &entries {
        payload.extract(entry, &staging.join(&entry.relative))?;
        files.push(entry.name.clone());
    }
    payload.write_program(&staging.join(UNINSTALLER))?;
    files.push(UNINSTALLER.to_owned());
    files.push(MANIFEST_NAME.to_owned());
    files.sort();
    files.dedup();
    let manifest = Manifest {
        version: version.to_owned(),
        files,
        explorer: wanted.explorer,
        path: wanted.path,
    };
    manifest.write(staging)?;
    Ok(manifest)
}

/// Moves the old install aside and the staged one into place. Returns the backup folder.
fn swap_in(
    locations: &Locations,
    staging: &Path,
    has_old: bool,
) -> Result<Option<PathBuf>, SetupError> {
    let install_dir = &locations.install_dir;
    let backup = if has_old {
        let backup = unique_sibling(locations, "old");
        if let Err(err) = rename_folder(install_dir, &backup) {
            discard_staging(staging);
            return Err(if is_in_use(&err) {
                SetupError::InUse(install_dir.clone())
            } else {
                SetupError::io("Could not move", install_dir, err)
            });
        }
        Some(backup)
    } else {
        // A folder without files (left by a previous uninstall) is replaced; a missing one is fine.
        remove_empty_folders(install_dir);
        None
    };
    if let Err(err) = rename_folder(staging, install_dir) {
        let cause = SetupError::io("Could not move", staging, err);
        // The previous version first: deleting the staged files can take a few seconds.
        let back = backup
            .as_ref()
            .map_or(Ok(()), |backup| rename_folder(backup, install_dir));
        discard_staging(staging);
        return Err(match (back, &backup) {
            (Err(back), Some(backup)) => SetupError::RollbackIncomplete {
                cause: Box::new(cause),
                detail: format!(
                    "the previous version stays in {} ({back}); rename it to {}",
                    backup.display(),
                    install_dir.display()
                ),
            },
            _ => cause,
        });
    }
    Ok(backup)
}

/// Renames a folder, retrying for a few seconds while the system says it is in use. Virus
/// scanners open freshly written programs for a moment; a folder with an open file in it cannot
/// be renamed until they let go.
fn rename_folder(from: &Path, to: &Path) -> io::Result<()> {
    let mut attempt = 0;
    loop {
        match fs::rename(from, to) {
            Err(err) if is_in_use(&err) && attempt < IN_USE_ATTEMPTS => {
                attempt += 1;
                std::thread::sleep(IN_USE_PAUSE);
            }
            result => return result,
        }
    }
}

/// Moves files the old record does not name (added by the user or the app) and empty folders
/// into the new install, recording each in `kept` (folders end in `/`). A file the new version
/// also has stays in the backup and is reported with it.
fn move_user_files(
    backup: &Path,
    install_dir: &Path,
    old: &Manifest,
    kept: &mut Vec<String>,
) -> Result<(), SetupError> {
    let read = |err| SetupError::io("Could not read", backup, err);
    for name in walk(backup).map_err(read)? {
        if old
            .files
            .iter()
            .any(|owned| owned.eq_ignore_ascii_case(&name))
        {
            continue;
        }
        if move_file(backup, install_dir, &name)
            .map_err(|err| SetupError::io("Could not move", backup.join(&name), err))?
        {
            kept.push(name);
        }
    }
    for folder in empty_folders(backup).map_err(read)? {
        if fs::symlink_metadata(install_dir.join(&folder)).is_err() {
            move_empty_folder(backup, install_dir, &folder)
                .map_err(|err| SetupError::io("Could not move", backup.join(&folder), err))?;
            kept.push(format!("{folder}/"));
        }
    }
    Ok(())
}
