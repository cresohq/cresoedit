//! GitHub release URLs: which repository, release, and asset a pasted link means, and which
//! asset of a release fits this machine.
//!
//! Accepted links (with or without `https://`):
//! - an asset: `github.com/<owner>/<repo>/releases/download/<tag>/<file>.zip`, also with
//!   `releases/latest/download/<file>.zip`
//! - a release page: `github.com/<owner>/<repo>/releases/tag/<tag>`
//! - the latest release: `github.com/<owner>/<repo>`, `…/releases`, `…/releases/latest`

#[cfg(test)]
mod tests;

use semver::Version;
use serde::{Deserialize, Serialize};

use super::AddonError;

/// Repository whose releases an extension was installed from; updates are looked up there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseSource {
    /// Account or organization.
    pub owner: String,
    /// Repository name.
    pub repository: String,
}

impl ReleaseSource {
    /// `owner/repository`, as shown to the user.
    pub fn label(&self) -> String {
        format!("{}/{}", self.owner, self.repository)
    }

    /// GitHub API URL of release `tag`, or of the latest release.
    pub(super) fn api_url(&self, tag: Option<&str>) -> String {
        let release = tag.map_or_else(|| "latest".to_owned(), |tag| format!("tags/{tag}"));
        format!(
            "https://api.github.com/repos/{}/{}/releases/{release}",
            self.owner, self.repository
        )
    }
}

/// What a pasted link points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ReleaseUrl {
    /// One release asset, downloaded as is.
    Asset {
        /// Repository of the asset.
        source: ReleaseSource,
        /// Normalized download URL.
        url: String,
    },
    /// A release (`None`: the latest one); the asset for this machine is picked from it.
    Release {
        /// Repository of the release.
        source: ReleaseSource,
        /// Tag of the release.
        tag: Option<String>,
    },
}

/// The parts of a GitHub API release that matter here.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct GithubRelease {
    /// Tag, for example `v1.2.0`.
    pub(super) tag_name: String,
    /// Attached files.
    #[serde(default)]
    pub(super) assets: Vec<GithubAsset>,
}

/// One attached file of a release.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct GithubAsset {
    /// File name.
    pub(super) name: String,
    /// Where the file downloads from.
    pub(super) browser_download_url: String,
}

fn invalid(reason: impl Into<String>) -> AddonError {
    AddonError::Release(reason.into())
}

/// Whether `url` downloads a release asset from github.com (any repository: GitHub answers with
/// the canonical name of a renamed or differently cased repository).
pub(super) fn is_release_download(url: &str) -> bool {
    let Some(path) = url.strip_prefix("https://github.com/") else {
        return false;
    };
    let segments: Vec<&str> = path.split('/').collect();
    matches!(segments.as_slice(), [owner, repository, "releases", "download", rest @ ..]
    if valid_owner(owner)
        && valid_repository(repository)
        && rest.len() >= 2
        && rest.iter().all(|segment| {
            !segment.is_empty()
                && *segment != ".."
                && *segment != "."
                && segment.bytes().all(|byte| byte.is_ascii_graphic() && !b"?#\\".contains(&byte))
        }))
}

/// Letters, digits, `.`, `_`, `+`, and `-`: what tags and asset names may use here.
fn safe_segment(text: &str) -> bool {
    !text.is_empty()
        && text != "."
        && text != ".."
        && text.len() <= 255
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._+-".contains(&byte))
}

fn valid_owner(owner: &str) -> bool {
    !owner.is_empty()
        && owner.len() <= 39
        && owner
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn valid_repository(repository: &str) -> bool {
    repository.len() <= 100 && safe_segment(repository) && !repository.contains('+')
}

/// Parses a pasted GitHub release link.
///
/// # Errors
/// Says what is wrong when `text` is not one of the accepted links.
pub(super) fn parse_url(text: &str) -> Result<ReleaseUrl, AddonError> {
    let text = text.trim();
    let rest = text
        .strip_prefix("https://")
        .or_else(|| (!text.contains("://")).then_some(text))
        .ok_or_else(|| invalid("Use an https:// link to a GitHub release"))?;
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let path = rest
        .strip_prefix("github.com/")
        .ok_or_else(|| invalid("Use a link to a release on github.com"))?;
    let path = path
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_end_matches('/');
    let segments: Vec<&str> = path.split('/').collect();
    let (owner, repository, rest) = match segments.as_slice() {
        [owner, repository, rest @ ..] => (*owner, *repository, rest),
        _ => return Err(invalid("The link names no repository")),
    };
    let repository = repository.strip_suffix(".git").unwrap_or(repository);
    if !valid_owner(owner) || !valid_repository(repository) {
        return Err(invalid("The link names no valid GitHub repository"));
    }
    let source = ReleaseSource {
        owner: owner.to_owned(),
        repository: repository.to_owned(),
    };
    let tag = |tag: &str| {
        if safe_segment(tag) {
            Ok(tag.to_owned())
        } else {
            Err(invalid(
                "The release tag may only use letters, digits, `.`, `_`, `+`, and `-`",
            ))
        }
    };
    let asset = |source: ReleaseSource, release: &str, name: &str| {
        if !safe_segment(name) || !name.to_ascii_lowercase().ends_with(".zip") {
            return Err(invalid("The release asset must be a ZIP package"));
        }
        let url = if release == "latest" {
            format!(
                "https://github.com/{}/{}/releases/latest/download/{name}",
                source.owner, source.repository
            )
        } else {
            format!(
                "https://github.com/{}/{}/releases/download/{}/{name}",
                source.owner,
                source.repository,
                tag(release)?
            )
        };
        Ok(ReleaseUrl::Asset { source, url })
    };
    match rest {
        [] | ["releases"] | ["releases", "latest"] => Ok(ReleaseUrl::Release { source, tag: None }),
        ["releases", "tag", release] => Ok(ReleaseUrl::Release {
            source,
            tag: Some(tag(release)?),
        }),
        ["releases", "download", release, name] => asset(source, release, name),
        ["releases", "latest", "download", name] => asset(source, "latest", name),
        _ => Err(invalid(
            "Use a link to a release, a release asset, or a repository on GitHub",
        )),
    }
}

/// The ZIP asset built for `platform`: its name ends in `-<platform>.zip`, as
/// `scripts/package-addon.py` and the template's workflow name them.
///
/// # Errors
/// Fails when no asset or more than one asset fits.
pub(super) fn select_asset<'a>(
    assets: &'a [GithubAsset],
    platform: &str,
) -> Result<&'a GithubAsset, AddonError> {
    let suffix = format!("-{platform}.zip");
    let matching: Vec<&GithubAsset> = assets
        .iter()
        .filter(|asset| {
            let name = asset.name.to_ascii_lowercase();
            name.ends_with(&suffix) || name == format!("{platform}.zip")
        })
        .collect();
    match matching.as_slice() {
        [asset] => Ok(asset),
        [] => Err(invalid(format!(
            "The release has no package for {platform} (a ZIP whose name ends in {suffix})"
        ))),
        several => Err(invalid(format!(
            "The release has {} packages for {platform}. Paste the link of the one to install",
            several.len()
        ))),
    }
}

/// The version a tag such as `v1.2.0` or `1.2.0` names.
pub(super) fn tag_version(tag: &str) -> Option<Version> {
    Version::parse(tag.strip_prefix(['v', 'V']).unwrap_or(tag)).ok()
}
