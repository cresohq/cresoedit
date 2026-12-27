//! The `claude-agent-acp` release CresoEdit installs.
//!
//! Install and update use the **newest stable release** on GitHub: its version comes from the
//! GitHub releases API, and every download is checked against the SHA-256 digest GitHub lists
//! for that asset. New adapter releases (and with them new Claude Code versions and models)
//! therefore reach users without a CresoEdit release.
//!
//! The release pinned below, with its built-in hashes, is the fallback when the GitHub API
//! cannot be reached or returns nothing usable (offline, rate limit) and no newer version is
//! installed. Raising it now and then
//! keeps that fallback fresh:
//! 1. Set the version in [`claude_acp_version!`] to the new release (without the leading `v`).
//! 2. Replace every hash in [`release_asset`] with the matching `digest` printed by
//!    `gh release view v<VERSION> -R agentclientprotocol/claude-agent-acp --json assets --jq '.assets[] | "\(.name) \(.digest | ltrimstr("sha256:"))"'`.
//! 3. Run the tests: they check that the version, the URLs, and the table agree.

use std::io::Read as _;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

/// How long an answer of the GitHub API is reused without asking again.
const LATEST_FRESH: Duration = Duration::from_mins(10);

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

/// The newest release GitHub reported, with the time of the answer.
static LATEST: Mutex<Option<(Instant, ResolvedRelease)>> = Mutex::new(None);

/// The release to install on this platform, for an adapter that is `installed` (its version) or
/// missing (`None`).
///
/// This is the newest release on GitHub. When GitHub cannot be asked, the pinned release takes
/// its place, but only if that is a step forward: reinstalling the version that is already there
/// would look like an update that did nothing.
///
/// # Errors
///
/// Returns why there is nothing to install, as a message for the user.
pub(in crate::cli_manager) fn resolve_release(
    installed: Option<&str>,
) -> Result<ResolvedRelease, String> {
    let name = current_asset_name().ok_or_else(|| {
        format!(
            "No standalone claude-agent-acp release for {}/{}; install via npm instead.",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    })?;
    let latest = latest_release(&LATEST, || fetch_latest_release(name));
    if let Err(err) = &latest {
        tracing::warn!(error = %err, "claude-agent-acp latest release lookup failed");
    }
    let pinned = current_release_asset().map(ResolvedRelease::from);
    choose_release(latest, pinned, installed)
}

/// Forgets the remembered release, so the next lookup asks GitHub again. For downloads that
/// failed: the release's files may have been replaced since.
pub(super) fn forget_latest_release() {
    *LATEST.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// The answer in `cache` while it is fresh, otherwise that of `fetch`.
///
/// One update asks several times (check, install, check of the result), and GitHub allows only
/// 60 anonymous requests per hour and address. Reusing the answer also installs exactly the
/// version that was offered. When `fetch` fails, an older answer still counts.
fn latest_release(
    cache: &Mutex<Option<(Instant, ResolvedRelease)>>,
    fetch: impl FnOnce() -> Result<ResolvedRelease, String>,
) -> Result<ResolvedRelease, String> {
    let known = cache.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let known = match known {
        Some((asked, release)) if asked.elapsed() < LATEST_FRESH => return Ok(release),
        known => known.map(|(_, release)| release),
    };
    match (fetch(), known) {
        (Ok(release), _) => {
            *cache.lock().unwrap_or_else(PoisonError::into_inner) =
                Some((Instant::now(), release.clone()));
            Ok(release)
        }
        (Err(err), Some(release)) => {
            tracing::debug!(error = %err, "using the last known claude-agent-acp release");
            Ok(release)
        }
        (Err(err), None) => Err(err),
    }
}

/// Picks between the `latest` lookup and the `pinned` release; see [`resolve_release`].
fn choose_release(
    latest: Result<ResolvedRelease, String>,
    pinned: Option<ResolvedRelease>,
    installed: Option<&str>,
) -> Result<ResolvedRelease, String> {
    match latest {
        Ok(latest) => Ok(newer_of(latest, pinned)),
        Err(err) => pinned
            .filter(|pinned| {
                installed.is_none_or(|installed| version_is_newer(&pinned.version, installed))
            })
            .ok_or(err),
    }
}

/// `latest`, unless the pinned release is newer (never go back below the pinned release).
fn newer_of(latest: ResolvedRelease, pinned: Option<ResolvedRelease>) -> ResolvedRelease {
    match pinned {
        Some(pinned) if version_is_newer(&pinned.version, &latest.version) => pinned,
        _ => latest,
    }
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
        .http_status_as_error(false)
        .build()
        .into();
    let mut response = agent
        .get(LATEST_RELEASE_API)
        .header("User-Agent", "CresoEdit")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|err| format!("Could not ask GitHub for the newest version: {err}"))?;
    let status = response.status().as_u16();
    if status != 200 {
        let header = |name: &str| response.headers().get(name)?.to_str().ok();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        return Err(lookup_status_error(
            status,
            header("x-ratelimit-remaining"),
            header("x-ratelimit-reset"),
            now,
        ));
    }
    let mut body = String::new();
    response
        .body_mut()
        .as_reader()
        .take(MAX_API_BYTES)
        .read_to_string(&mut body)
        .map_err(|err| format!("read {LATEST_RELEASE_API}: {err}"))?;
    parse_latest_release(&body, asset)
}

/// Explains an unsuccessful GitHub API answer, naming the request limit when that is the reason.
///
/// `remaining` and `reset` (Unix seconds) are GitHub's rate-limit headers, `now` is Unix seconds.
fn lookup_status_error(
    status: u16,
    remaining: Option<&str>,
    reset: Option<&str>,
    now: u64,
) -> String {
    let limited = status == 429 || (status == 403 && remaining == Some("0"));
    if !limited {
        return format!("Could not ask GitHub for the newest version (HTTP {status}).");
    }
    let minutes = reset
        .and_then(|reset| reset.parse::<u64>().ok())
        .map(|reset| reset.saturating_sub(now).div_ceil(60).max(1));
    let retry = match minutes {
        Some(1) => String::from("in a minute"),
        Some(minutes) => format!("in {minutes} minutes"),
        None => String::from("later"),
    };
    format!("GitHub's hourly request limit for your network is used up. Try again {retry}.")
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
mod tests;
