//! Downloads the package of an update and puts it in place.

use std::ffi::OsString;
use std::fs;
#[cfg(unix)]
use std::fs::Permissions;
use std::io;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use tracing::{info, warn};

use crate::UpdateError;
use crate::install::{Installation, PackageKind};
use crate::release::AvailableUpdate;
use crate::verify::fetch_verified;

/// Top folder of the `.tar.gz` package, and the path of the binary's folder below it.
const ARCHIVE_ROOT: &str = "cresoedit";
const PAYLOAD_IN_PREFIX: &str = "lib/cresoedit";
const BINARY_NAME: &str = "cresoedit";

/// What [`apply_update`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Installed {
    /// The new version is in place. Start `restart` to use it.
    Replaced {
        /// The program to start.
        restart: PathBuf,
    },
    /// The package was downloaded and verified. The system's installer has to install it.
    Downloaded {
        /// The downloaded `.deb` or pacman package.
        package: PathBuf,
    },
    /// Windows: the setup program was downloaded and its checksum and signature verified. It
    /// installs the update once CresoEdit exits (see [`crate::start_setup`]).
    Staged {
        /// The verified setup program.
        setup: PathBuf,
    },
}

/// Downloads the package of `update`, verifies its checksum and installs it over `installation`.
///
/// - `AppImage`: the file is replaced.
/// - `.tar.gz`: the folder with the binary (`lib/cresoedit`) is replaced, and the desktop entry
///   and icons beside it are refreshed. Other files in the same prefix are not touched.
/// - `.deb` and pacman package: it is saved to `downloads` for the system's installer.
/// - A distribution package: nothing is done; its package manager updates it.
/// - The Windows setup program: it is saved to `downloads` once its checksum and its signature
///   by the pinned release key match. Nothing is installed yet.
///
/// Nothing of the installation changes unless the download matches its checksum.
///
/// # Errors
/// When the release has no package for this installation, the installation cannot be written,
/// the download fails or does not match, or the archive is not a CresoEdit package.
pub fn apply_update(
    update: &AvailableUpdate,
    installation: &Installation,
    downloads: &Path,
) -> Result<Installed, UpdateError> {
    let package = update.package.as_ref().ok_or(UpdateError::NoPackage)?;
    // Each system has its own package kinds; anything else is a mistake in the detection.
    if cfg!(windows) != (installation.kind == PackageKind::WindowsSetup) {
        return Err(UpdateError::NoPackage);
    }
    match installation.kind {
        PackageKind::AppImage => {
            let image = &installation.target;
            let partial = sibling(image, ".update")?;
            fetch_verified(package, &partial).map_err(|err| not_writable(err, image.parent()))?;
            install_appimage(&partial, image)?;
            info!(version = %update.version, "Replaced the AppImage");
            Ok(Installed::Replaced {
                restart: image.clone(),
            })
        }
        PackageKind::Tarball => {
            let payload = &installation.target;
            let staging = sibling(payload, ".update")?;
            // Before the download: a prefix that cannot be written fails at once.
            reset_dir(&staging).map_err(|err| not_writable(err.into(), payload.parent()))?;
            let archive = staging.join(&package.asset.name);
            let result = fetch_verified(package, &archive)
                .and_then(|()| replace_payload(&archive, &staging, payload));
            let _ = fs::remove_dir_all(&staging);
            result?;
            crate::menu_entry::repair_menu_entry(installation);
            info!(version = %update.version, "Replaced the installed files");
            Ok(Installed::Replaced {
                restart: payload.join(BINARY_NAME),
            })
        }
        // Its files belong to the package manager; the release has no package for it anyway.
        PackageKind::System => Err(UpdateError::NoPackage),
        PackageKind::Deb | PackageKind::Pacman => {
            fs::create_dir_all(downloads)?;
            let file = downloads.join(&package.asset.name);
            fetch_verified(package, &file)?;
            Ok(Installed::Downloaded { package: file })
        }
        PackageKind::WindowsSetup => {
            // However the package was put together, this kind is never installed unsigned.
            if package.signature_url.is_none() {
                return Err(UpdateError::Signature(String::from(
                    "the release has no signature for it",
                )));
            }
            let setup = stage_setup(downloads, &package.asset.name, |partial| {
                fetch_verified(package, partial)
            })?;
            info!(version = %update.version, "Downloaded and verified the setup program");
            Ok(Installed::Staged { setup })
        }
    }
}

/// Downloads the setup program named `name` into `dir` with `fetch` under a `.part` name and
/// gives it its real name only once `fetch` has verified it, so nothing unverified ever carries
/// the name of a program.
pub(crate) fn stage_setup(
    dir: &Path,
    name: &str,
    fetch: impl FnOnce(&Path) -> Result<(), UpdateError>,
) -> Result<PathBuf, UpdateError> {
    fs::create_dir_all(dir)?;
    let partial = dir.join(format!("{name}.part"));
    let setup = dir.join(name);
    if let Err(err) = fetch(&partial) {
        let _ = fs::remove_file(&partial);
        return Err(err);
    }
    // A setup program an earlier attempt left there is replaced.
    match fs::remove_file(&setup) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => {
            let _ = fs::remove_file(&partial);
            return Err(err.into());
        }
        _ => {}
    }
    creso_core::sharing::rename(&partial, &setup).inspect_err(|_| {
        let _ = fs::remove_file(&partial);
    })?;
    Ok(setup)
}

/// A hidden path next to `path`: `.NAME<suffix>` in the same folder, so a rename stays on one
/// file system.
pub(crate) fn sibling(path: &Path, suffix: &str) -> Result<PathBuf, UpdateError> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(UpdateError::NotWritable(path.to_path_buf()));
    };
    let mut hidden = OsString::from(".");
    hidden.push(name);
    hidden.push(suffix);
    Ok(parent.join(hidden))
}

/// Names the folder in the error when it could not be written.
pub(crate) fn not_writable(err: UpdateError, dir: Option<&Path>) -> UpdateError {
    match (err, dir) {
        (UpdateError::Io(err), Some(dir)) if err.kind() == io::ErrorKind::PermissionDenied => {
            UpdateError::NotWritable(dir.to_path_buf())
        }
        (err, _) => err,
    }
}

pub(crate) fn reset_dir(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    fs::create_dir(dir)
}

/// Makes the verified download `partial` the `AppImage` at `image`. The running app keeps the
/// old file open until it exits.
#[cfg(windows)]
const fn install_appimage(_: &Path, _: &Path) -> Result<(), UpdateError> {
    Err(UpdateError::NoPackage)
}

#[cfg(unix)]
fn install_appimage(partial: &Path, image: &Path) -> Result<(), UpdateError> {
    fs::set_permissions(partial, Permissions::from_mode(0o755))?;
    fs::rename(partial, image).map_err(|err| {
        let _ = fs::remove_file(partial);
        not_writable(err.into(), image.parent())
    })
}

/// Unpacks `archive` in `staging` and swaps its `lib/cresoedit` with `payload`. The old folder
/// comes back when the swap fails.
fn replace_payload(archive: &Path, staging: &Path, payload: &Path) -> Result<(), UpdateError> {
    let mut command = Command::new("tar");
    creso_core::child_env::sanitize(&mut command);
    let output = command
        .arg("-xzf")
        .arg(archive)
        .arg("--no-same-owner")
        .arg("-C")
        .arg(staging)
        .output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = stderr
            .lines()
            .next()
            .unwrap_or("tar failed")
            .trim()
            .to_owned();
        return Err(UpdateError::Archive(reason));
    }
    let new_prefix = staging.join(ARCHIVE_ROOT);
    let new_payload = new_prefix.join(PAYLOAD_IN_PREFIX);
    if !new_payload.join(BINARY_NAME).is_file() {
        return Err(UpdateError::Archive(String::from("the program is missing")));
    }

    let previous = sibling(payload, ".previous")?;
    match fs::remove_dir_all(&previous) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err.into()),
        _ => {}
    }
    fs::rename(payload, &previous).map_err(|err| not_writable(err.into(), payload.parent()))?;
    if let Err(err) = fs::rename(&new_payload, payload) {
        if let Err(restore) = fs::rename(&previous, payload) {
            warn!(%restore, "Could not put the previous version back");
        }
        return Err(err.into());
    }
    let _ = fs::remove_dir_all(&previous);

    // `payload` is `<prefix>/lib/cresoedit`: refresh the desktop entry and icons of that prefix.
    if let Some(prefix) = payload.parent().and_then(Path::parent) {
        refresh_files(&new_prefix.join("share"), &prefix.join("share"));
    }
    Ok(())
}

/// Copies every file below `from` over the same path below `to`. Used for the desktop entry,
/// icons and metadata; a failure only leaves an older file in place, so it is logged and skipped.
fn refresh_files(from: &Path, to: &Path) {
    let entries = match fs::read_dir(from) {
        Ok(entries) => entries,
        Err(err) => {
            warn!(path = %from.display(), %err, "Could not refresh the desktop files");
            return;
        }
    };
    for entry in entries.flatten() {
        let source = entry.path();
        let dest = to.join(entry.file_name());
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        let result = if is_dir {
            fs::create_dir_all(&dest).map(|()| refresh_files(&source, &dest))
        } else {
            fs::copy(&source, &dest).map(drop)
        };
        if let Err(err) = result {
            warn!(path = %dest.display(), %err, "Could not refresh a desktop file");
        }
    }
}

#[cfg(test)]
mod tests;
