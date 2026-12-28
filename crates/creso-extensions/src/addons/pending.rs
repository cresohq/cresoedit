//! Packages that were read and validated but wait for the user's trust before they are stored:
//! a chosen native ZIP, a GitHub release download, or an update from that release repository.
//!
//! Reading never stores anything. Only [`AddonStore::install_pending`], which the UI calls after
//! the trust dialog was accepted, writes the package to the add-on directory.

use std::fs::{self, File};
use std::io;
use std::path::Path;

use super::github_release::{self, GithubRelease, ReleaseSource, ReleaseUrl};
use super::manifest::MAX_NATIVE_PACKAGE;
use super::{AddonError, AddonManifest, AddonStore, catalog, host_platform, package, read_limited};

/// Largest GitHub API answer read.
const MAX_API_RESPONSE: usize = 1024 * 1024;

/// A validated package waiting for the user's trust.
#[derive(Debug)]
pub struct PendingInstall {
    bytes: Vec<u8>,
    manifest: AddonManifest,
    source: Option<ReleaseSource>,
}

impl PendingInstall {
    /// The package's manifest, for the trust dialog.
    pub const fn manifest(&self) -> &AddonManifest {
        &self.manifest
    }

    /// The release repository the package came from, if any.
    pub const fn source(&self) -> Option<&ReleaseSource> {
        self.source.as_ref()
    }
}

impl AddonStore {
    /// Validates `bytes` as an installable package without storing it.
    fn prepare(
        bytes: Vec<u8>,
        source: Option<ReleaseSource>,
    ) -> Result<PendingInstall, AddonError> {
        let package = package::Package::read(&bytes)?;
        package.check_compatibility()?;
        Ok(PendingInstall {
            manifest: package.manifest,
            bytes,
            source,
        })
    }

    /// Reads a ZIP the user chose, for the trust dialog. Run in the background.
    ///
    /// # Errors
    /// Fails when the archive cannot be read or is not a valid package for this machine.
    pub fn prepare_local(&self, path: &Path) -> Result<PendingInstall, AddonError> {
        let bytes = read_limited(File::open(path)?, MAX_NATIVE_PACKAGE)?;
        Self::prepare(bytes, None)
    }

    /// Downloads the package a GitHub release link points at (for a release page, the asset for
    /// this machine), for the trust dialog. Run in the background.
    ///
    /// # Errors
    /// Fails for links that are not GitHub releases, failed downloads, releases without a
    /// package for this platform, and invalid packages.
    pub fn prepare_from_url(&self, url: &str) -> Result<PendingInstall, AddonError> {
        let agent = catalog::agent();
        let (source, download) = match github_release::parse_url(url)? {
            ReleaseUrl::Asset { source, url } => (source, url),
            ReleaseUrl::Release { source, tag } => {
                let release = fetch_release(&agent, &source, tag.as_deref())?;
                let url = release_asset(&release)?;
                (source, url)
            }
        };
        let bytes = download_package(&agent, &download)?;
        Self::prepare(bytes, Some(source))
    }

    /// Looks for a newer version of `id` in the release repository it was installed from.
    /// Returns `None` when the installed version is current. Run in the background.
    ///
    /// # Errors
    /// Fails when `id` was not installed from a release, and for failed requests and invalid
    /// packages.
    pub fn prepare_update(&self, id: &str) -> Result<Option<PendingInstall>, AddonError> {
        super::check_id(id)?;
        let source = self
            .release_source(id)
            .ok_or(AddonError::Invalid("not installed from a GitHub release"))?;
        let installed = package::read_manifest(File::open(self.marker(id, "zip"))?)?;
        let agent = catalog::agent();
        let release = fetch_release(&agent, &source, None)?;
        if github_release::tag_version(&release.tag_name)
            .is_some_and(|version| version <= installed.version)
        {
            return Ok(None);
        }
        let url = release_asset(&release)?;
        let pending = Self::prepare(download_package(&agent, &url)?, Some(source))?;
        if pending.manifest.id != id {
            return Err(AddonError::Release(format!(
                "The latest release contains another extension ({})",
                pending.manifest.id
            )));
        }
        Ok((pending.manifest.version > installed.version).then_some(pending))
    }

    /// Stores a package the user trusted, and remembers its release repository for updates.
    ///
    /// # Errors
    /// Fails when the package cannot be stored.
    pub fn install_pending(&self, pending: PendingInstall) -> Result<(), AddonError> {
        let PendingInstall {
            bytes,
            manifest,
            source,
        } = pending;
        self.store_archive(&bytes, Some(&manifest), true, source.as_ref())
    }

    /// The release repository `id` was installed from.
    pub(super) fn release_source(&self, id: &str) -> Option<ReleaseSource> {
        match fs::read(self.marker(id, "source")) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .inspect_err(|error| {
                    tracing::warn!(%id, %error, "the release source of an extension is damaged");
                })
                .ok(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                // Only updates depend on it; the extension itself still loads.
                tracing::warn!(%id, %error, "could not read the release source of an extension");
                None
            }
        }
    }

    /// Remembers `source` for `id`, or forgets it for packages from elsewhere.
    pub(super) fn set_release_source(
        &self,
        id: &str,
        source: Option<&ReleaseSource>,
    ) -> Result<(), AddonError> {
        let path = self.marker(id, "source");
        let Some(source) = source else {
            return super::remove_file(&path).map_err(AddonError::from);
        };
        let mut file = tempfile::NamedTempFile::new_in(&self.directory)?;
        serde_json::to_writer(&mut file, source)?;
        creso_core::sharing::persist(file, &path)?;
        Ok(())
    }
}

fn fetch_release(
    agent: &ureq::Agent,
    source: &ReleaseSource,
    tag: Option<&str>,
) -> Result<GithubRelease, AddonError> {
    let bytes =
        catalog::fetch(agent, &source.api_url(tag), MAX_API_RESPONSE).map_err(
            |error| match error {
                AddonError::Download(error) if matches!(*error, ureq::Error::StatusCode(404)) => {
                    AddonError::Release(format!(
                        "{} has no such release, or the repository is private",
                        source.label()
                    ))
                }
                other => other,
            },
        )?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Download URL of the release asset for this machine.
fn release_asset(release: &GithubRelease) -> Result<String, AddonError> {
    let asset = github_release::select_asset(&release.assets, &host_platform())?;
    if !github_release::is_release_download(&asset.browser_download_url) {
        return Err(AddonError::Release(
            "The release asset is not hosted by GitHub".into(),
        ));
    }
    Ok(asset.browser_download_url.clone())
}

fn download_package(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, AddonError> {
    catalog::fetch_with_timeout(
        agent,
        url,
        MAX_NATIVE_PACKAGE,
        catalog::download_timeout(MAX_NATIVE_PACKAGE),
    )
}
