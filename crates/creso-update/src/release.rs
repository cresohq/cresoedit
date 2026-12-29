//! The latest release on GitHub and the package in it for this installation.

use semver::Version;
use serde::Deserialize;

use crate::UpdateError;
use crate::checksum::CHECKSUM_SUFFIX;
use crate::download;
use crate::install::{Arch, Installation, PackageKind};
use crate::signature::{SIGNATURE_SUFFIX, release_key};

/// Repository whose releases are the updates. The owner is the same as `GITHUB_OWNER` in
/// `creso-extensions` (`addons/catalog.rs`).
const RELEASES_REPO: &str = "cresohq/cresoedit";
/// Upper bound for the release description.
const MAX_RELEASE_BYTES: u64 = 2 * 1024 * 1024;

/// A file of a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    /// File name.
    pub name: String,
    /// Download address.
    pub url: String,
    /// Size in bytes.
    pub size: u64,
}

/// A published release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Version from the release tag (`v2.3.0`).
    pub version: Version,
    /// Web page of the release.
    pub page_url: String,
    /// Files of the release.
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct ReleaseDto {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    assets: Vec<AssetDto>,
}

#[derive(Deserialize)]
struct AssetDto {
    name: String,
    browser_download_url: String,
    size: u64,
}

impl Release {
    /// Reads a release from the JSON of the GitHub API.
    ///
    /// # Errors
    /// When the JSON has another shape, the tag is no version, or an address is not `https`.
    pub fn parse(json: &str) -> Result<Self, UpdateError> {
        let dto: ReleaseDto =
            serde_json::from_str(json).map_err(|err| UpdateError::Release(err.to_string()))?;
        let tag = dto.tag_name.trim();
        let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag))
            .map_err(|err| UpdateError::Release(format!("tag {tag}: {err}")))?;
        if !dto.html_url.starts_with("https://github.com/") {
            return Err(UpdateError::Release(String::from(
                "unexpected release page",
            )));
        }
        // An offline rehearsal (debug builds only) serves its assets from this machine.
        let rehearsal = crate::rehearsal::current().feed.is_some();
        let assets = dto
            .assets
            .into_iter()
            .map(|asset| {
                let url = &asset.browser_download_url;
                if url.starts_with("https://") || (rehearsal && crate::rehearsal::is_loopback(url))
                {
                    Ok(Asset {
                        name: asset.name,
                        url: asset.browser_download_url,
                        size: asset.size,
                    })
                } else {
                    Err(UpdateError::Release(format!(
                        "{} has no https address",
                        asset.name
                    )))
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            version,
            page_url: dto.html_url,
            assets,
        })
    }

    pub(crate) fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }
}

/// The package of a release for one installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// The package file.
    pub asset: Asset,
    /// Address of its checksum file.
    pub checksum_url: String,
    /// Address of its minisign signature, which must match [`crate::WINDOWS_RELEASE_KEY`].
    /// `Some` for the Windows setup program, `None` for the Linux packages.
    pub signature_url: Option<String>,
}

/// A release that is newer than the running version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    /// Its version.
    pub version: Version,
    /// Its web page.
    pub page_url: String,
    /// The package for this installation. `None` when the release has none, when no package
    /// installed the running build, or when a distribution's package manager updates it.
    pub package: Option<Package>,
}

/// The update `release` offers over the version `current`; `None` when it is not newer.
#[must_use]
pub fn available_update(
    current: &str,
    release: &Release,
    installation: Option<&Installation>,
    arch: Option<Arch>,
) -> Option<AvailableUpdate> {
    let current = Version::parse(current).ok()?;
    if release.version <= current {
        return None;
    }
    let package = installation
        .zip(arch)
        .and_then(|(installation, arch)| package_for(release, installation.kind, arch));
    Some(AvailableUpdate {
        version: release.version.clone(),
        page_url: release.page_url.clone(),
        package,
    })
}

/// The package of `kind` in `release`. It counts only together with its checksum file, and the
/// Windows setup program also only with its signature and a pinned release key.
fn package_for(release: &Release, kind: PackageKind, arch: Arch) -> Option<Package> {
    package_with_key(release, kind, arch, release_key().is_some())
}

/// [`package_for`] with whether a release key is pinned.
pub(crate) fn package_with_key(
    release: &Release,
    kind: PackageKind,
    arch: Arch,
    key_pinned: bool,
) -> Option<Package> {
    let name = kind.asset_name(&release.version, arch)?;
    let asset = release.asset(&name)?.clone();
    let checksum = release.asset(&format!("{name}{CHECKSUM_SUFFIX}"))?;
    let signature_url = if kind.is_signed() {
        if !key_pinned {
            return None;
        }
        Some(
            release
                .asset(&format!("{name}{SIGNATURE_SUFFIX}"))?
                .url
                .clone(),
        )
    } else {
        None
    };
    Some(Package {
        asset,
        checksum_url: checksum.url.clone(),
        signature_url,
    })
}

/// Asks GitHub for the latest release (no drafts, no pre-releases).
///
/// # Errors
/// When the request fails or the answer cannot be read.
pub fn fetch_latest_release() -> Result<Release, UpdateError> {
    let url = crate::rehearsal::current()
        .feed
        .unwrap_or_else(|| format!("https://api.github.com/repos/{RELEASES_REPO}/releases/latest"));
    let json = download::fetch_text(&download::agent(), &url, MAX_RELEASE_BYTES)
        .map_err(name_rate_limit)?;
    Release::parse(&json)
}

/// Asks GitHub for the release of `version`.
///
/// # Errors
/// [`UpdateError::NoPackage`] when there is none; otherwise as [`fetch_latest_release`].
#[cfg(unix)]
pub(crate) fn fetch_release(version: &Version) -> Result<Release, UpdateError> {
    let url = crate::rehearsal::current().feed.unwrap_or_else(|| {
        format!("https://api.github.com/repos/{RELEASES_REPO}/releases/tags/v{version}")
    });
    let release = fetch_release_from(&download::agent(), &url)?;
    if release.version == *version {
        Ok(release)
    } else {
        Err(UpdateError::NoPackage)
    }
}

#[cfg(unix)]
fn fetch_release_from(agent: &ureq::Agent, url: &str) -> Result<Release, UpdateError> {
    let json = download::fetch_text(agent, url, MAX_RELEASE_BYTES).map_err(|err| match err {
        UpdateError::Http(http) if matches!(*http, ureq::Error::StatusCode(404)) => {
            UpdateError::NoPackage
        }
        other => name_rate_limit(other),
    })?;
    Release::parse(&json)
}

/// GitHub refuses requests over its hourly limit with 403 or 429.
fn name_rate_limit(err: UpdateError) -> UpdateError {
    match err {
        UpdateError::Http(http) if matches!(*http, ureq::Error::StatusCode(403 | 429)) => {
            UpdateError::RateLimited
        }
        other => other,
    }
}

#[cfg(test)]
mod tests;
