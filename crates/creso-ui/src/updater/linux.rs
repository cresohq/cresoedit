//! Linux backend of the updater: the latest GitHub release, through `creso-update`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use creso_core::APP_VERSION;
use creso_update::{Arch, AvailableUpdate, Installation, Installed, PackageKind};
use tracing::warn;

use super::UpdateError;

/// Records when the last automatic check ran, in the state directory.
const LAST_CHECK_FILE: &str = "last-update-check";

/// A newer release, and the installation it would update.
#[derive(Debug, Clone)]
pub(super) struct Found {
    pub(super) update: Arc<AvailableUpdate>,
    /// `None` when no package installed this build (`cargo build`).
    installation: Option<Installation>,
}

/// What the app can do about an available update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Offer {
    /// macOS: Sparkle downloads, installs and relaunches.
    Sparkle,
    /// Download the package and replace the installed files (`AppImage`, `.tar.gz`).
    Replace,
    /// Download the `.deb` for the system's installer.
    Deb,
    /// A distribution package (AUR): tell the user to update with the package manager.
    PackageManager,
    /// Only point to the release page.
    ReleasePage,
}

impl Found {
    pub(super) fn offer(&self) -> Offer {
        let kind = self
            .installation
            .as_ref()
            .map(|installation| installation.kind);
        match (self.update.package.is_some(), kind) {
            (_, Some(PackageKind::System)) => Offer::PackageManager,
            (true, Some(PackageKind::Deb)) => Offer::Deb,
            (true, Some(PackageKind::AppImage | PackageKind::Tarball)) => Offer::Replace,
            _ => Offer::ReleasePage,
        }
    }
}

fn last_check_path() -> PathBuf {
    creso_core::app_state_dir().join(LAST_CHECK_FILE)
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// How the running build was installed. Reads a marker file: background only.
pub(super) fn installation() -> Option<Installation> {
    let exe = std::env::current_exe().ok()?;
    let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from);
    Installation::detect(&exe, appimage.as_deref())
}

/// Seconds until the daily check is due. `None` when no package installed this build: it is
/// never checked automatically. Background only.
pub(super) fn seconds_until_check_due() -> Option<u64> {
    installation()?;
    let last = creso_update::read_last_check(&last_check_path());
    Some(creso_update::seconds_until_due(last, unix_now()))
}

/// Looks for a newer release. Background only.
pub(super) fn probe(automatic: bool) -> Result<Option<Found>, UpdateError> {
    let installation = installation();
    if automatic && installation.is_none() {
        return Err(UpdateError::Unbundled);
    }
    let release = creso_update::fetch_latest_release()?;
    if automatic && let Err(err) = creso_update::write_last_check(&last_check_path(), unix_now()) {
        warn!(%err, "Could not record the update check");
    }
    let update = creso_update::available_update(
        APP_VERSION,
        &release,
        installation.as_ref(),
        Arch::current(),
    );
    Ok(update.map(|update| Found {
        update: Arc::new(update),
        installation,
    }))
}

/// Downloads, verifies and installs the update. Background only.
pub(super) fn install(found: Option<&Found>) -> Result<Installed, UpdateError> {
    let (update, installation) = found
        .and_then(|found| Some((&found.update, found.installation.as_ref()?)))
        .ok_or(creso_update::UpdateError::NoPackage)?;
    Ok(creso_update::apply_update(
        update,
        installation,
        &creso_core::downloads_dir(),
    )?)
}

/// The command that installs a downloaded `.deb`, with the path quoted for a shell.
pub(super) fn install_command(package: &Path) -> String {
    let path = package.display().to_string().replace('\'', r"'\''");
    format!("sudo apt install '{path}'")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(kind: Option<PackageKind>, has_package: bool) -> Found {
        let package = has_package.then(|| creso_update::Package {
            asset: creso_update::Asset {
                name: String::from("package"),
                url: String::from("https://example.com/package"),
                size: 1,
            },
            checksum_url: String::from("https://example.com/package.sha256"),
        });
        Found {
            update: Arc::new(AvailableUpdate {
                version: creso_update::Version::new(2, 3, 0),
                page_url: String::from("https://github.com/cresohq/cresoedit/releases/tag/v2.3.0"),
                package,
            }),
            installation: kind.map(|kind| Installation {
                kind,
                target: PathBuf::from("/opt/cresoedit/lib/cresoedit"),
            }),
        }
    }

    #[test]
    fn the_offer_follows_the_installation() {
        assert_eq!(
            found(Some(PackageKind::AppImage), true).offer(),
            Offer::Replace
        );
        assert_eq!(
            found(Some(PackageKind::Tarball), true).offer(),
            Offer::Replace
        );
        assert_eq!(found(Some(PackageKind::Deb), true).offer(), Offer::Deb);
        // No package for this installation, or no packaged installation: the release page.
        assert_eq!(
            found(Some(PackageKind::Deb), false).offer(),
            Offer::ReleasePage
        );
        assert_eq!(found(None, false).offer(), Offer::ReleasePage);
        // A distribution package is updated by its package manager, whatever the release has.
        for has_package in [false, true] {
            assert_eq!(
                found(Some(PackageKind::System), has_package).offer(),
                Offer::PackageManager
            );
        }
    }

    #[test]
    fn nothing_is_installed_without_a_package_and_an_installation() {
        for candidate in [
            None,
            Some(found(None, false)),
            Some(found(Some(PackageKind::Deb), false)),
            Some(found(Some(PackageKind::System), false)),
        ] {
            assert!(matches!(
                install(candidate.as_ref()),
                Err(UpdateError::Release(creso_update::UpdateError::NoPackage))
            ));
        }
    }

    #[test]
    fn the_install_command_quotes_the_path() {
        assert_eq!(
            install_command(Path::new("/home/u/Downloads/cresoedit_2.3.0_amd64.deb")),
            "sudo apt install '/home/u/Downloads/cresoedit_2.3.0_amd64.deb'"
        );
        assert_eq!(
            install_command(Path::new("/home/u/it's here/a.deb")),
            r"sudo apt install '/home/u/it'\''s here/a.deb'"
        );
    }
}
