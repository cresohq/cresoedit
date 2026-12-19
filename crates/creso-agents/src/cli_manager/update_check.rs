//! Latest-version lookups for installed provider CLIs.

use std::env;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;
use tracing::debug;

use super::claude_install::release::CLAUDE_ACP_VERSION;
use super::run_probe_command;
use crate::{CliStatus, InstallMethod, ProviderId};

/// Maximum time allowed for remote latest-version lookups.
const UPDATE_CHECK_TIMEOUT: Duration = Duration::from_secs(8);

/// Antigravity standalone release manifests (`{os}_{arch}.json`).
const ANTIGRAVITY_MANIFEST_BASE: &str =
    "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests";

/// Codex standalone release channel metadata.
const CODEX_LATEST_CHANNEL_URL: &str = "https://releases.openai.com/codex/channels/latest";

/// Latest stable npm release of the Claude Code ACP adapter.
const CLAUDE_ACP_LATEST_URL: &str =
    "https://registry.npmjs.org/@agentclientprotocol%2fclaude-agent-acp/latest";
const PI_ACP_LATEST_URL: &str = "https://registry.npmjs.org/pi-acp/latest";
/// Latest stable npm release of GitHub Copilot CLI.
const COPILOT_LATEST_URL: &str = "https://registry.npmjs.org/@github%2fcopilot/latest";
/// Latest stable npm release of Qwen Code.
const QWEN_LATEST_URL: &str = "https://registry.npmjs.org/@qwen-code%2fqwen-code/latest";
/// Grok Build stable channel pointer; its first line is the newest version.
const GROK_STABLE_CHANNEL_URL: &str = "https://x.ai/cli/stable";

/// Looks up the newest release of an installed provider CLI and records whether it is newer.
pub(super) fn enrich_update_availability(status: &mut CliStatus) {
    let Some(binary) = status.binary_path.as_deref() else {
        return;
    };
    let outcome = match status.provider {
        ProviderId::Cursor => probe_cursor_update(binary),
        ProviderId::Antigravity => probe_antigravity_update(status.version.as_deref()),
        ProviderId::Codex => probe_codex_update(status.version.as_deref()),
        // The standalone installer only installs the pinned, hash-checked release, so only
        // npm installs are compared with the registry.
        ProviderId::Claude if status.install_method == Some(InstallMethod::Npm) => {
            probe_npm_adapter_update(CLAUDE_ACP_LATEST_URL, status.version.as_deref())
        }
        ProviderId::Claude => Ok(finish_remote_update_check(
            status.version.as_deref(),
            String::from(CLAUDE_ACP_VERSION),
        )),
        ProviderId::Pi => probe_npm_adapter_update(PI_ACP_LATEST_URL, status.version.as_deref()),
        ProviderId::Copilot => {
            probe_npm_adapter_update(COPILOT_LATEST_URL, status.version.as_deref())
        }
        ProviderId::Qwen => probe_npm_adapter_update(QWEN_LATEST_URL, status.version.as_deref()),
        ProviderId::Grok => probe_grok_update(status.version.as_deref()),
        ProviderId::OpenCode => return,
    };
    match outcome {
        Ok(check) => {
            status.latest_version = Some(check.latest_version);
            status.update_available = Some(check.update_available);
        }
        Err(err) => {
            debug!(
                provider = status.provider.as_str(),
                error = %err,
                "CLI update check failed"
            );
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UpdateCheck {
    latest_version: String,
    update_available: bool,
}

#[derive(Debug, Deserialize)]
struct CursorAboutJson {
    #[serde(default, rename = "latestVersion")]
    latest_version: Option<String>,
    #[serde(default, rename = "latestStatus")]
    latest_status: Option<String>,
    #[serde(default, rename = "cliVersion")]
    cli_version: Option<String>,
}

#[derive(Debug, Deserialize)]
struct VersionManifest {
    version: String,
}

#[derive(Debug, Deserialize)]
struct CodexChannelLatest {
    #[serde(default)]
    tag_name: Option<String>,
}

fn probe_cursor_update(binary: &Path) -> Result<UpdateCheck, String> {
    let output = run_probe_command(binary, &["about", "--format", "json"], &[])?;
    let about: CursorAboutJson =
        serde_json::from_str(output.trim()).map_err(|err| format!("cursor about json: {err}"))?;
    let latest = about
        .latest_version
        .filter(|v| !v.is_empty())
        .ok_or_else(|| String::from("cursor about missing latestVersion"))?;
    let current = about
        .cli_version
        .filter(|v| !v.is_empty())
        .unwrap_or_default();
    let update_available = match about.latest_status.as_deref() {
        Some("update_available") => true,
        Some("up_to_date") => false,
        _ => !current.is_empty() && version_is_newer(&latest, &current),
    };
    Ok(UpdateCheck {
        latest_version: latest,
        update_available,
    })
}

fn probe_antigravity_update(current_version: Option<&str>) -> Result<UpdateCheck, String> {
    let platform = antigravity_manifest_platform()
        .ok_or_else(|| String::from("unsupported platform for antigravity update check"))?;
    let url = format!("{ANTIGRAVITY_MANIFEST_BASE}/{platform}.json");
    let body = http_get_text(&url)?;
    let manifest: VersionManifest =
        serde_json::from_str(&body).map_err(|err| format!("antigravity manifest: {err}"))?;
    Ok(finish_remote_update_check(
        current_version,
        manifest.version,
    ))
}

fn probe_codex_update(current_version: Option<&str>) -> Result<UpdateCheck, String> {
    let body = http_get_text(CODEX_LATEST_CHANNEL_URL)?;
    let channel: CodexChannelLatest =
        serde_json::from_str(&body).map_err(|err| format!("codex channel: {err}"))?;
    let tag = channel
        .tag_name
        .filter(|v| !v.is_empty())
        .ok_or_else(|| String::from("codex channel missing tag_name"))?;
    let latest = normalize_version_token(&tag)
        .ok_or_else(|| format!("could not parse codex tag '{tag}'"))?
        .to_owned();
    Ok(finish_remote_update_check(current_version, latest))
}

fn probe_grok_update(current_version: Option<&str>) -> Result<UpdateCheck, String> {
    let body = http_get_text(GROK_STABLE_CHANNEL_URL)?;
    let latest = parse_channel_pointer(&body)
        .ok_or_else(|| String::from("grok stable channel has no version"))?;
    Ok(finish_remote_update_check(current_version, latest))
}

/// Reads the version from a plain-text channel pointer (first non-empty line).
fn parse_channel_pointer(body: &str) -> Option<String> {
    body.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .and_then(normalize_version_token)
        .filter(|version| version.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(ToOwned::to_owned)
}

fn probe_npm_adapter_update(
    url: &str,
    current_version: Option<&str>,
) -> Result<UpdateCheck, String> {
    let body = http_get_text(url)?;
    let manifest: VersionManifest =
        serde_json::from_str(&body).map_err(|err| format!("npm ACP adapter manifest: {err}"))?;
    Ok(finish_remote_update_check(
        current_version,
        manifest.version,
    ))
}

fn finish_remote_update_check(
    current_version: Option<&str>,
    latest_version: String,
) -> UpdateCheck {
    let update_available = current_version
        .and_then(normalize_version_token)
        .is_some_and(|current| version_is_newer(&latest_version, current));
    UpdateCheck {
        latest_version,
        update_available,
    }
}

fn http_get_text(url: &str) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(UPDATE_CHECK_TIMEOUT))
        .build()
        .into();
    let mut response = agent
        .get(url)
        .header("User-Agent", "CresoEdit")
        .call()
        .map_err(|err| format!("GET {url}: {err}"))?;
    let mut body = String::new();
    response
        .body_mut()
        .as_reader()
        .take(64 * 1024)
        .read_to_string(&mut body)
        .map_err(|err| format!("read {url}: {err}"))?;
    Ok(body)
}

fn antigravity_manifest_platform() -> Option<&'static str> {
    let os = match env::consts::OS {
        "macos" => "darwin",
        "linux" => "linux",
        _ => return None,
    };
    let arch = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        _ => return None,
    };
    Some(match (os, arch) {
        ("darwin", "arm64") => "darwin_arm64",
        ("darwin", "amd64") => "darwin_amd64",
        ("linux", "arm64") => "linux_arm64",
        ("linux", "amd64") => "linux_amd64",
        _ => return None,
    })
}

/// Extracts a comparable version token from CLI/`--version` or release-tag text.
pub(super) fn normalize_version_token(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_prefix = trimmed
        .strip_prefix("rust-v")
        .or_else(|| trimmed.strip_prefix("v"))
        .unwrap_or(trimmed);
    let candidate = without_prefix
        .split_whitespace()
        .find(|part| part.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .unwrap_or(without_prefix)
        .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-' && c != '_')
        // Sentence punctuation after the version (`GitHub Copilot CLI 1.0.123.`).
        .trim_end_matches(['.', '-', '_']);
    if candidate.is_empty() {
        None
    } else {
        Some(candidate)
    }
}

/// Returns `true` when `latest` is strictly newer than `current`.
pub(super) fn version_is_newer(latest: &str, current: &str) -> bool {
    let Some(latest_n) = normalize_version_token(latest) else {
        return latest.trim() != current.trim();
    };
    let Some(current_n) = normalize_version_token(current) else {
        return true;
    };
    if latest_n == current_n {
        return false;
    }
    match (
        parse_version_parts(latest_n),
        parse_version_parts(current_n),
    ) {
        (Some(latest_parts), Some(current_parts)) => latest_parts > current_parts,
        _ => latest_n != current_n,
    }
}

fn parse_version_parts(version: &str) -> Option<Vec<u64>> {
    let primary = version.split('-').next().unwrap_or(version);
    let mut parts = Vec::new();
    for piece in primary.split('.') {
        if piece.is_empty() {
            return None;
        }
        let Ok(value) = piece.parse::<u64>() else {
            return None;
        };
        parts.push(value);
    }
    if parts.is_empty() { None } else { Some(parts) }
}

#[cfg(test)]
mod tests {
    use super::{CursorAboutJson, finish_remote_update_check, parse_channel_pointer};

    #[test]
    fn reads_grok_channel_pointer_and_compares_versions() {
        assert_eq!(
            parse_channel_pointer("\n1.0.104\n").as_deref(),
            Some("1.0.104")
        );
        assert_eq!(parse_channel_pointer("<html>"), None);
        assert_eq!(parse_channel_pointer(""), None);

        let check = finish_remote_update_check(Some("grok 1.0.99"), String::from("1.0.104"));
        assert!(check.update_available);
        let check = finish_remote_update_check(Some("1.0.104"), String::from("1.0.104"));
        assert!(!check.update_available);
        let check = finish_remote_update_check(None, String::from("1.0.104"));
        assert!(!check.update_available);
    }

    #[test]
    fn parses_cursor_about_update_status() -> Result<(), Box<dyn std::error::Error>> {
        let sample = r#"{
                "cliVersion": "2026.11.22-e9042b2",
                "latestStatus": "update_available",
                "latestVersion": "2026.11.28-abcdef0"
            }"#;
        let about: CursorAboutJson = serde_json::from_str(sample)?;
        assert_eq!(about.latest_status.as_deref(), Some("update_available"));
        assert_eq!(about.latest_version.as_deref(), Some("2026.11.28-abcdef0"));
        Ok(())
    }

    #[test]
    fn standalone_claude_compares_with_the_pinned_release_offline() {
        use crate::{CliStatus, InstallMethod, ProviderId};

        let status = |version: &str| CliStatus {
            provider: ProviderId::Claude,
            binary_path: Some(std::path::PathBuf::from("/nonexistent/claude-agent-acp")),
            version: Some(version.to_owned()),
            latest_version: None,
            update_available: None,
            install_method: Some(InstallMethod::Standalone),
            healthy: true,
            detail: None,
        };
        let mut old = status("0.1.0");
        super::enrich_update_availability(&mut old);
        assert_eq!(
            old.latest_version.as_deref(),
            Some(super::CLAUDE_ACP_VERSION)
        );
        assert_eq!(old.update_available, Some(true));

        let mut pinned = status(super::CLAUDE_ACP_VERSION);
        super::enrich_update_availability(&mut pinned);
        assert_eq!(pinned.update_available, Some(false));
    }
}
