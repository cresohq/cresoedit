//! The pinned `claude-agent-acp` release CresoEdit installs, with the SHA-256 of every asset.
//!
//! **Updating the pinned version** is a change in this file only:
//! 1. Set the version in [`claude_acp_version!`] to the new release (without the leading `v`).
//! 2. Replace every hash in [`release_asset`] with the matching `digest` printed by
//!    `gh release view v<VERSION> -R agentclientprotocol/claude-agent-acp --json assets --jq '.assets[] | "\(.name) \(.digest | ltrimstr("sha256:"))"'`.
//! 3. Run the tests: they check that the version, the URLs, and the table agree.

/// The pinned version as a literal, so `concat!` can build constant URLs from it.
macro_rules! claude_acp_version {
    () => {
        "0.118.1"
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

/// The `claude-agent-acp` release installed and updated by CresoEdit.
pub const CLAUDE_ACP_VERSION: &str = claude_acp_version!();

/// Web page of the pinned release.
pub const CLAUDE_ACP_RELEASE_PAGE: &str = claude_acp_release_page!();

/// GitHub repository the release assets are downloaded from.
const RELEASES_BASE: &str = "https://github.com/agentclientprotocol/claude-agent-acp/releases";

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

/// Returns the archive of the pinned release for the given target, if one is published.
#[must_use]
pub(in crate::cli_manager) fn release_asset(
    os: &str,
    arch: &str,
    is_musl: bool,
) -> Option<ReleaseAsset> {
    let (name, sha256) = match (os, arch, is_musl) {
        ("macos", "aarch64", _) => (
            "claude-agent-acp-darwin-arm64.zip",
            "70b58429c886114e06c808ae7f3fa5367999920d2859eceaff6321aa431cabf0",
        ),
        ("macos", "x86_64", _) => (
            "claude-agent-acp-darwin-x64.zip",
            "e3a36cbbeb9bd322ece5c8acd032a07858ad50a3a2f6b26a796caf1d8d7c54a5",
        ),
        ("linux", "x86_64", false) => (
            "claude-agent-acp-linux-x64.tar.gz",
            "803c87cf98d0b4e2b2ac14bf7d29b8c95618df77f6be6bf6b6d1170ec6b568d3",
        ),
        ("linux", "x86_64", true) => (
            "claude-agent-acp-linux-x64-musl.tar.gz",
            "a8da9bcf2ef1d717641e1f81a1a5b68747affe0fa0c4271a2a14eed629fd833c",
        ),
        ("linux", "aarch64", false) => (
            "claude-agent-acp-linux-arm64.tar.gz",
            "fe94ba58d0057920098b038c367af9ccf8bdc129cdaaf4f158876b22a54907bb",
        ),
        ("linux", "aarch64", true) => (
            "claude-agent-acp-linux-arm64-musl.tar.gz",
            "61078c8cdcb82e9ace63b7ab7ba6910e2b5d526069ca95c0ab8615f3d93d771b",
        ),
        ("windows", "x86_64", _) => (
            "claude-agent-acp-windows-x64.zip",
            "85c91056fc299783b94dbb2bf73589b8f13b5ed77320baefcf75f867ea39222b",
        ),
        ("windows", "aarch64", _) => (
            "claude-agent-acp-windows-arm64.zip",
            "8736f2bed479f92ae9531d43a0fc47308d506ba5d456034cb2c4c7bbe1ac7019",
        ),
        _ => return None,
    };
    Some(ReleaseAsset { name, sha256 })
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
