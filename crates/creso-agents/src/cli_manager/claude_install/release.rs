//! The `claude-agent-acp` release CresoEdit installs.
//!
//! Install and update use the **newest stable release** on GitHub: its version comes from the
//! GitHub releases API, and every download is checked against the SHA-256 digest GitHub lists
//! for that asset. New adapter releases (and with them new Claude Code versions and models)
//! therefore reach users without a CresoEdit release.
//!
//! The release pinned below, with its built-in hashes, is the fallback when the GitHub API
//! cannot be reached or returns nothing usable (offline, rate limit). Raising it now and then
//! keeps that fallback fresh:
//! 1. Set the version in [`claude_acp_version!`] to the new release (without the leading `v`).
//! 2. Replace every hash in [`release_asset`] with the matching `digest` printed by
//!    `gh release view v<VERSION> -R agentclientprotocol/claude-agent-acp --json assets --jq '.assets[] | "\(.name) \(.digest | ltrimstr("sha256:"))"'`.
//! 3. Run the tests: they check that the version, the URLs, and the table agree.

use std::io::Read as _;
use std::time::Duration;

use serde::Deserialize;

use super::super::update_check::version_is_newer;

/// The pinned version as a literal, so `concat!` can build constant URLs from it.
macro_rules! claude_acp_version {
    () => {
        "0.119.2"
    };
}

/// Release page URL of the pinned version (a literal for `concat!` and `const` contexts).
macro_rules! claude_acp_release_page {
    () => {
        concat!(
            "https://github.com/agentclientprotocol/claude-agent-acp/releases/tag/v",
            $crate::cli_manager::claude_acp_version!()
        )
    };
}
pub(crate) use {claude_acp_release_page, claude_acp_version};

/// The pinned fallback release of `claude-agent-acp`.
pub const CLAUDE_ACP_VERSION: &str = claude_acp_version!();

/// Web page of the pinned release.
pub const CLAUDE_ACP_RELEASE_PAGE: &str = claude_acp_release_page!();

/// GitHub repository the release assets are downloaded from.
pub(in crate::cli_manager) const RELEASES_BASE: &str =
    "https://github.com/agentclientprotocol/claude-agent-acp/releases";

/// GitHub API address of the newest stable (not draft, not prerelease) release.
const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/agentclientprotocol/claude-agent-acp/releases/latest";

/// Time allowed for the GitHub API lookup.
const API_TIMEOUT: Duration = Duration::from_secs(10);

/// Upper bound on the API response (release notes included).
const MAX_API_BYTES: u64 = 4 * 1024 * 1024;

/// One downloadable archive of the pinned release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::cli_manager) struct ReleaseAsset {
    /// File name of the archive in the release.
    pub name: &'static str,
    /// Expected SHA-256 of the archive, lowercase hex.
    pub sha256: &'static str,
}

impl ReleaseAsset {
    /// Download URL of this asset in the pinned release.
    pub(in crate::cli_manager) fn url(self) -> String {
        format!(
            "{RELEASES_BASE}/download/v{CLAUDE_ACP_VERSION}/{}",
            self.name
        )
    }
}

/// The release archive to install for this platform: version, download address, and hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::cli_manager) struct ResolvedRelease {
    /// Version without the leading `v`.
    pub version: String,
    /// File name of the archive.
    pub name: String,
    /// Download address of the archive.
    pub url: String,
    /// Expected SHA-256 of the archive, lowercase hex.
    pub sha256: String,
}

impl From<ReleaseAsset> for ResolvedRelease {
    fn from(asset: ReleaseAsset) -> Self {
        Self {
            version: String::from(CLAUDE_ACP_VERSION),
            name: String::from(asset.name),
            url: asset.url(),
            sha256: String::from(asset.sha256),
        }
    }
}

/// File name of the release archive for a target, if the project publishes one.
#[must_use]
pub(in crate::cli_manager) fn asset_name(
    os: &str,
    arch: &str,
    is_musl: bool,
) -> Option<&'static str> {
    Some(match (os, arch, is_musl) {
        ("macos", "aarch64", _) => "claude-agent-acp-darwin-arm64.zip",
        ("macos", "x86_64", _) => "claude-agent-acp-darwin-x64.zip",
        ("linux", "x86_64", false) => "claude-agent-acp-linux-x64.tar.gz",
        ("linux", "x86_64", true) => "claude-agent-acp-linux-x64-musl.tar.gz",
        ("linux", "aarch64", false) => "claude-agent-acp-linux-arm64.tar.gz",
        ("linux", "aarch64", true) => "claude-agent-acp-linux-arm64-musl.tar.gz",
        ("windows", "x86_64", _) => "claude-agent-acp-windows-x64.zip",
        ("windows", "aarch64", _) => "claude-agent-acp-windows-arm64.zip",
        _ => return None,
    })
}

/// Returns the archive of the pinned release for the given target, if one is published.
#[must_use]
pub(in crate::cli_manager) fn release_asset(
    os: &str,
    arch: &str,
    is_musl: bool,
) -> Option<ReleaseAsset> {
    let name = asset_name(os, arch, is_musl)?;
    let sha256 = match name {
        "claude-agent-acp-darwin-arm64.zip" => {
            "0a17566de066e66845f328516ac9aa0bb9831c9abc3232efdf8762359d4ef294"
        }
        "claude-agent-acp-darwin-x64.zip" => {
            "f6fe77f61ccb7c2e723fcd554c1c244cdce3332d2817c32ccbc7a6eb61d52021"
        }
        "claude-agent-acp-linux-x64.tar.gz" => {
            "ab2a823c1f5d6c724b2fdea075ee8c7998f4a0507357d574c94f01cd71d36979"
        }
        "claude-agent-acp-linux-x64-musl.tar.gz" => {
            "1dcbdc0f06caa7123a9ce8fc17dbed25965ce3e2b8ca01cc40af0ded644d0fd8"
        }
        "claude-agent-acp-linux-arm64.tar.gz" => {
            "aabd21e155e23adcc9ee79eb832ea5da3f7a5abf163638472b762c7c2a47cf64"
        }
        "claude-agent-acp-linux-arm64-musl.tar.gz" => {
            "f608095ad8607143fdddb5b4ddb9153c0bebe5f8a3fa1f46e50aa973fe7000bf"
        }
        "claude-agent-acp-windows-x64.zip" => {
            "527cb9598971dd7121bb8dd374cde7ef70e192356e8454d59f73b2ddae9fff31"
        }
        "claude-agent-acp-windows-arm64.zip" => {
            "b74218b2e38484a026759e90464b0dbea2b882cc331461e4b9a494006cea40eb"
        }
        _ => return None,
    };
    Some(ReleaseAsset { name, sha256 })
}

/// File name of the release archive for the platform CresoEdit was built for.
#[must_use]
pub(in crate::cli_manager) fn current_asset_name() -> Option<&'static str> {
    asset_name(
        std::env::consts::OS,
        std::env::consts::ARCH,
        cfg!(target_env = "musl"),
    )
}

/// The archive of the pinned release for the platform CresoEdit was built for.
#[must_use]
pub(in crate::cli_manager) fn current_release_asset() -> Option<ReleaseAsset> {
    release_asset(
        std::env::consts::OS,
        std::env::consts::ARCH,
        cfg!(target_env = "musl"),
    )
}

/// The release to install on this platform: the newest one on GitHub, or the pinned release
/// when GitHub cannot be asked. `None` when no archive is published for this platform.
#[must_use]
pub(in crate::cli_manager) fn resolve_current_release() -> Option<ResolvedRelease> {
    let name = current_asset_name()?;
    let pinned = current_release_asset().map(ResolvedRelease::from);
    match fetch_latest_release(name) {
        Ok(latest) => Some(newer_of(latest, pinned)),
        Err(err) => {
            tracing::debug!(error = %err, "claude-agent-acp latest release lookup failed");
            pinned
        }
    }
}

/// `latest`, unless the pinned release is newer (never go back below the pinned release).
fn newer_of(latest: ResolvedRelease, pinned: Option<ResolvedRelease>) -> ResolvedRelease {
    match pinned {
        Some(pinned) if version_is_newer(&pinned.version, &latest.version) => pinned,
        _ => latest,
    }
}

/// Newest stable version on GitHub, falling back to the pinned one.
#[must_use]
pub(in crate::cli_manager) fn latest_known_version() -> String {
    resolve_current_release().map_or_else(|| String::from(CLAUDE_ACP_VERSION), |r| r.version)
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    #[serde(default)]
    digest: Option<String>,
}

/// Asks the GitHub API for the newest stable release and picks the archive `asset`.
fn fetch_latest_release(asset: &str) -> Result<ResolvedRelease, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(API_TIMEOUT))
        .build()
        .into();
    let mut response = agent
        .get(LATEST_RELEASE_API)
        .header("User-Agent", "CresoEdit")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|err| format!("GET {LATEST_RELEASE_API}: {err}"))?;
    let mut body = String::new();
    response
        .body_mut()
        .as_reader()
        .take(MAX_API_BYTES)
        .read_to_string(&mut body)
        .map_err(|err| format!("read {LATEST_RELEASE_API}: {err}"))?;
    parse_latest_release(&body, asset)
}

/// Reads the version and the archive `asset` (with its SHA-256) from a GitHub release JSON.
pub(in crate::cli_manager) fn parse_latest_release(
    body: &str,
    asset: &str,
) -> Result<ResolvedRelease, String> {
    let release: GithubRelease =
        serde_json::from_str(body).map_err(|err| format!("GitHub release JSON: {err}"))?;
    if release.draft || release.prerelease {
        return Err(format!("{} is not a stable release", release.tag_name));
    }
    let version = release
        .tag_name
        .strip_prefix('v')
        .unwrap_or(&release.tag_name)
        .to_owned();
    // The version becomes part of a URL path: allow only plain version characters.
    if !version.starts_with(|c: char| c.is_ascii_digit())
        || !version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
    {
        return Err(format!("unexpected release tag '{}'", release.tag_name));
    }
    let entry = release
        .assets
        .iter()
        .find(|entry| entry.name == asset)
        .ok_or_else(|| format!("release v{version} has no {asset}"))?;
    let sha256 = entry
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .map(str::to_ascii_lowercase)
        .filter(|hex| hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| format!("release v{version} lists no SHA-256 for {asset}"))?;
    Ok(ResolvedRelease {
        url: format!("{RELEASES_BASE}/download/v{version}/{asset}"),
        version,
        name: asset.to_owned(),
        sha256,
    })
}

#[cfg(test)]
mod tests {
    use super::{CLAUDE_ACP_VERSION, ResolvedRelease, newer_of, parse_latest_release};

    const ASSET: &str = "claude-agent-acp-linux-x64.tar.gz";
    const HASH: &str = "ab2a823c1f5d6c724b2fdea075ee8c7998f4a0507357d574c94f01cd71d36979";

    fn release_json(tag: &str, digest: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"body":"notes",
                "assets":[{{"name":"other.zip","digest":"sha256:{HASH}"}},
                          {{"name":"{ASSET}","digest":"{digest}"}}]}}"#
        )
    }

    #[test]
    fn reads_version_url_and_hash_of_the_platform_asset() -> Result<(), String> {
        let release = parse_latest_release(
            &release_json("v1.2.3", &format!("sha256:{}", HASH.to_uppercase())),
            ASSET,
        )?;
        assert_eq!(
            release,
            ResolvedRelease {
                version: String::from("1.2.3"),
                name: String::from(ASSET),
                url: format!(
                    "https://github.com/agentclientprotocol/claude-agent-acp/releases/download/v1.2.3/{ASSET}"
                ),
                sha256: String::from(HASH),
            }
        );
        Ok(())
    }

    #[test]
    fn refuses_releases_without_a_usable_hash_or_tag() {
        let ok_digest = format!("sha256:{HASH}");
        assert!(parse_latest_release(&release_json("v1.2.3", "md5:abc"), ASSET).is_err());
        assert!(parse_latest_release(&release_json("v1.2.3", "sha256:abc"), ASSET).is_err());
        assert!(parse_latest_release(&release_json("v1.2.3", &ok_digest), "missing.zip").is_err());
        assert!(parse_latest_release(&release_json("v../../x", &ok_digest), ASSET).is_err());
        assert!(parse_latest_release(&release_json("latest", &ok_digest), ASSET).is_err());
        let prerelease = release_json("v1.2.3", &ok_digest)
            .replace(r#""prerelease":false"#, r#""prerelease":true"#);
        assert!(parse_latest_release(&prerelease, ASSET).is_err());
        assert!(parse_latest_release("<html>", ASSET).is_err());
    }

    #[test]
    fn never_installs_an_older_release_than_the_pinned_one() -> Result<(), String> {
        let pinned = ResolvedRelease {
            version: String::from(CLAUDE_ACP_VERSION),
            name: String::from(ASSET),
            url: String::from("pinned"),
            sha256: String::from(HASH),
        };
        let older =
            parse_latest_release(&release_json("v0.0.1", &format!("sha256:{HASH}")), ASSET)?;
        assert_eq!(newer_of(older, Some(pinned.clone())), pinned);
        let newer =
            parse_latest_release(&release_json("v999.0.0", &format!("sha256:{HASH}")), ASSET)?;
        assert_eq!(newer_of(newer.clone(), Some(pinned)), newer);
        Ok(())
    }
}
