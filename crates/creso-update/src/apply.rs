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
use crate::checksum::digest_for;
use crate::download;
use crate::install::{Installation, PackageKind};
use crate::release::{AvailableUpdate, Package};

/// Upper bound for a checksum file.
const MAX_CHECKSUM_BYTES: u64 = 4 * 1024;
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
        /// The downloaded `.deb` file.
        package: PathBuf,
    },
}

/// Downloads the package of `update`, verifies its checksum and installs it over `installation`.
///
/// - `AppImage`: the file is replaced.
/// - `.tar.gz`: the folder with the binary (`lib/cresoedit`) is replaced, and the desktop entry
///   and icons beside it are refreshed. Other files in the same prefix are not touched.
/// - `.deb`: the package is saved to `downloads` for the system's installer.
/// - A distribution package: nothing is done; its package manager updates it.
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
    if cfg!(windows) {
        return Err(UpdateError::NoPackage);
    }
    let package = update.package.as_ref().ok_or(UpdateError::NoPackage)?;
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
            info!(version = %update.version, "Replaced the installed files");
            Ok(Installed::Replaced {
                restart: payload.join(BINARY_NAME),
            })
        }
        // Its files belong to the package manager; the release has no package for it anyway.
        PackageKind::System => Err(UpdateError::NoPackage),
        PackageKind::Deb => {
            fs::create_dir_all(downloads)?;
            let file = downloads.join(&package.asset.name);
            fetch_verified(package, &file)?;
            Ok(Installed::Downloaded { package: file })
        }
    }
}

/// Downloads `package` to `dest`. `dest` only stays when it matches the release's checksum.
fn fetch_verified(package: &Package, dest: &Path) -> Result<(), UpdateError> {
    let agent = download::agent();
    let checksums = download::fetch_text(&agent, &package.checksum_url, MAX_CHECKSUM_BYTES)?;
    let expected = digest_for(&checksums, &package.asset.name)
        .ok_or_else(|| UpdateError::Release(format!("no checksum for {}", package.asset.name)))?;
    let actual = download::download(&agent, &package.asset, dest)?;
    if actual != expected {
        let _ = fs::remove_file(dest);
        return Err(UpdateError::ChecksumMismatch);
    }
    Ok(())
}

/// A hidden path next to `path`: `.NAME<suffix>` in the same folder, so a rename stays on one
/// file system.
fn sibling(path: &Path, suffix: &str) -> Result<PathBuf, UpdateError> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(UpdateError::NotWritable(path.to_path_buf()));
    };
    let mut hidden = OsString::from(".");
    hidden.push(name);
    hidden.push(suffix);
    Ok(parent.join(hidden))
}

/// Names the folder in the error when it could not be written.
fn not_writable(err: UpdateError, dir: Option<&Path>) -> UpdateError {
    match (err, dir) {
        (UpdateError::Io(err), Some(dir)) if err.kind() == io::ErrorKind::PermissionDenied => {
            UpdateError::NotWritable(dir.to_path_buf())
        }
        (err, _) => err,
    }
}

fn reset_dir(dir: &Path) -> io::Result<()> {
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
    let Ok(entries) = fs::read_dir(from) else {
        return;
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
