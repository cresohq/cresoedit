//! Uninstalling: removes what the install record names and nothing else. User data
//! (`%APPDATA%\cresoedit`) and files the user put into the install folder stay.

use std::fs;
use std::path::{Path, PathBuf};

use crate::files::{remove_listed, walk};
use crate::install::Lock;
use crate::integration::{self, Changes, Integrations};
use crate::{APP_EXE, Locations, MANIFEST_NAME, Manifest, Registry, SetupError, Shell};

#[cfg(test)]
mod tests;

/// What an uninstall did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uninstalled {
    /// The version that was installed.
    pub version: String,
    /// Files that stayed in the install folder: added by the user, or setup could not delete them.
    pub kept: Vec<PathBuf>,
    /// Program files setup could not delete. The install record, the uninstaller, and the entry
    /// in Installed apps stay then, so the uninstall can run again.
    pub failed: Vec<PathBuf>,
    /// The running uninstaller, which is part of the install, has to be deleted after it exits
    /// (with its folder, if that is empty then).
    pub delete_after_exit: Option<PathBuf>,
}

/// Removes the install in `locations`. `running` is the uninstaller's own path: when the record
/// names it, it is left for [`Uninstalled::delete_after_exit`].
///
/// # Errors
///
/// [`SetupError::NotInstalled`] without an install record, [`SetupError::Linked`] for a linked
/// install folder, [`SetupError::InUse`] while CresoEdit runs (nothing is removed then), and
/// registry errors before any file is deleted.
pub fn uninstall(
    locations: &Locations,
    registry: &mut dyn Registry,
    shell: &dyn Shell,
    running: Option<&Path>,
) -> Result<Uninstalled, SetupError> {
    let _lock = Lock::take(locations)?;
    let install_dir = &locations.install_dir;
    if fs::symlink_metadata(install_dir).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(SetupError::Linked(install_dir.clone()));
    }
    let manifest = Manifest::read(install_dir)?
        .ok_or_else(|| SetupError::NotInstalled(install_dir.clone()))?;
    let running_name = running
        .and_then(|running| name_inside(install_dir, running))
        .filter(|own| {
            manifest
                .files
                .iter()
                .any(|name| name.eq_ignore_ascii_case(own))
        });
    let is_running = |name: &str| {
        running_name
            .as_ref()
            .is_some_and(|own| own.eq_ignore_ascii_case(name))
    };
    for name in manifest.files.iter().filter(|name| !is_running(name)) {
        let path = install_dir.join(name);
        if shell.in_use(&path) {
            return Err(SetupError::InUse(path));
        }
    }
    // The Explorer menu and PATH first: they point at programs that are about to go.
    integration::apply(
        registry,
        &mut Changes::default(),
        install_dir,
        Integrations::default(),
    )?;
    let shortcut = locations.shortcut();
    let ours = shell
        .shortcut_target(&shortcut)
        .is_some_and(|target| same_path(&target, &install_dir.join(APP_EXE)));
    if ours && let Err(err) = fs::remove_file(&shortcut) {
        tracing::warn!("could not delete {}: {err}", shortcut.display());
    }
    // The record and the uninstaller go last, so a failed uninstall can run again.
    let (last, first): (Vec<String>, Vec<String>) = manifest
        .files
        .iter()
        .filter(|name| !is_running(name))
        .cloned()
        .partition(|name| name.eq_ignore_ascii_case(MANIFEST_NAME));
    let failed = remove_listed(install_dir, &first);
    let finished = failed.is_empty();
    if finished {
        remove_listed(install_dir, &last);
        integration::remove_uninstall_entry(registry, install_dir)?;
    }
    let mut kept = Vec::new();
    if fs::symlink_metadata(install_dir).is_ok() {
        for name in walk(install_dir).unwrap_or_default() {
            let path = install_dir.join(&name);
            let ours = is_running(&name)
                || failed.contains(&path)
                || (!finished && name.eq_ignore_ascii_case(MANIFEST_NAME));
            if !ours {
                kept.push(path);
            }
        }
    }
    Ok(Uninstalled {
        version: manifest.version,
        kept,
        failed,
        delete_after_exit: running_name
            .filter(|_| finished)
            .map(|name| install_dir.join(name)),
    })
}

/// Whether two paths name the same file, compared without case after resolving them.
fn same_path(a: &Path, b: &Path) -> bool {
    let resolve = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    resolve(a)
        .to_string_lossy()
        .eq_ignore_ascii_case(&resolve(b).to_string_lossy())
}

/// `uninstall.exe` when `file` lies directly in `dir`.
fn name_inside(dir: &Path, file: &Path) -> Option<String> {
    let parent = file.parent()?;
    if !same_path(parent, dir) {
        return None;
    }
    file.file_name()
        .map(|name| name.to_string_lossy().into_owned())
}
