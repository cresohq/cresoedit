//! Standalone binary installer and updater for the Claude Code ACP adapter (`claude-agent-acp`).
//!
//! Downloads the official prebuilt release archive from GitHub Releases so Claude Code works
//! without requiring `npm` or `Node.js` on the machine.

use std::env;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use async_channel::Sender;

use super::{detect_cli, enriched_path_env};
use crate::{CliTaskEvent, ProviderId};

/// Base URL for the latest GitHub Release assets of `claude-agent-acp`.
const CLAUDE_ACP_RELEASE_DOWNLOAD_BASE: &str =
    "https://github.com/agentclientprotocol/claude-agent-acp/releases/latest/download";

/// Detail shown when the standalone `claude` CLI is installed but the ACP adapter is missing.
pub const CLAUDE_CLI_DETECTED_DETAIL: &str =
    "Claude CLI found — install the ACP adapter to connect your existing sign-in";

/// Searches the enriched PATH for the standalone `claude` CLI executable.
pub fn find_standalone_claude_cli() -> Option<PathBuf> {
    let search_path = enriched_path_env();
    env::split_paths(&search_path)
        .map(|dir| dir.join("claude"))
        .find(|candidate| super::is_executable_file(candidate))
}

pub(super) fn is_direct_claude_cli(binary: &Path) -> bool {
    binary.file_name().is_some_and(|name| name == "claude")
}

/// Generous download timeout for the standalone archive (~200 MiB).
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

/// Hard upper bound on downloaded archive size (512 MiB).
const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;

/// Returns the standalone release archive filename for the given target tuple.
#[must_use]
pub(super) fn release_asset_name(os: &str, arch: &str, is_musl: bool) -> Option<&'static str> {
    match (os, arch, is_musl) {
        ("macos", "aarch64", _) => Some("claude-agent-acp-darwin-arm64.zip"),
        ("macos", "x86_64", _) => Some("claude-agent-acp-darwin-x64.zip"),
        ("linux", "x86_64", false) => Some("claude-agent-acp-linux-x64.tar.gz"),
        ("linux", "x86_64", true) => Some("claude-agent-acp-linux-x64-musl.tar.gz"),
        ("linux", "aarch64", false) => Some("claude-agent-acp-linux-arm64.tar.gz"),
        ("linux", "aarch64", true) => Some("claude-agent-acp-linux-arm64-musl.tar.gz"),
        _ => None,
    }
}

/// Spawns a background thread that downloads and installs the standalone `claude-agent-acp`
/// release into `~/.local/share/claude-agent-acp/` and symlinks `~/.local/bin/claude-agent-acp`.
pub(super) fn spawn_standalone_install(
    custom_override: Option<PathBuf>,
    labels: (&'static str, &'static str),
    tx: Sender<CliTaskEvent>,
) {
    let _ = thread::Builder::new()
        .name(String::from("creso-cli-claude-install"))
        .spawn(move || {
            let (ok_prefix, err_prefix) = labels;
            let outcome = run_standalone_install(&tx);
            let status = detect_cli(ProviderId::Claude, custom_override.as_deref());
            match outcome {
                Ok(()) => {
                    let ver = status
                        .version
                        .as_deref()
                        .map_or_else(String::new, |v| format!(" ({v})"));
                    let _ = tx.send_blocking(CliTaskEvent::Finished {
                        provider: ProviderId::Claude,
                        success: true,
                        status,
                        message: format!("{ok_prefix} {}{ver}", ProviderId::Claude.display_name()),
                    });
                }
                Err(err) => {
                    let _ = tx.send_blocking(CliTaskEvent::LogLine {
                        provider: ProviderId::Claude,
                        line: err.clone(),
                    });
                    let _ = tx.send_blocking(CliTaskEvent::Finished {
                        provider: ProviderId::Claude,
                        success: false,
                        status,
                        message: format!("{err_prefix}: {err}"),
                    });
                }
            }
        });
}

fn emit_log(tx: &Sender<CliTaskEvent>, line: impl Into<String>) {
    let _ = tx.send_blocking(CliTaskEvent::LogLine {
        provider: ProviderId::Claude,
        line: line.into(),
    });
}

fn run_standalone_install(tx: &Sender<CliTaskEvent>) -> Result<(), String> {
    let asset = release_asset_name(
        env::consts::OS,
        env::consts::ARCH,
        cfg!(target_env = "musl"),
    )
    .ok_or_else(|| {
        format!(
            "No standalone claude-agent-acp release for {}/{}; install via npm instead.",
            env::consts::OS,
            env::consts::ARCH
        )
    })?;
    let home = dirs::home_dir()
        .ok_or_else(|| String::from("Could not determine home directory for installation."))?;
    let share_parent = home.join(".local").join("share");
    let bin_dir = home.join(".local").join("bin");
    fs::create_dir_all(&share_parent)
        .map_err(|err| format!("Failed to create {}: {err}", share_parent.display()))?;
    fs::create_dir_all(&bin_dir)
        .map_err(|err| format!("Failed to create {}: {err}", bin_dir.display()))?;

    let staging = tempfile::tempdir_in(&share_parent)
        .map_err(|err| format!("Failed to create staging directory: {err}"))?;
    let archive_path = staging.path().join(asset);
    let url = format!("{CLAUDE_ACP_RELEASE_DOWNLOAD_BASE}/{asset}");

    emit_log(tx, format!("Downloading {url}"));
    download_to_file(&url, &archive_path)?;

    emit_log(tx, format!("Extracting {asset}…"));
    let installed_bin = install_from_archive(
        &archive_path,
        asset,
        &share_parent,
        &bin_dir,
        staging.path(),
    )?;
    emit_log(tx, format!("Installed {}", installed_bin.display()));
    Ok(())
}

fn download_to_file(url: &str, dest: &Path) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(DOWNLOAD_TIMEOUT))
        .build()
        .into();
    let mut response = agent
        .get(url)
        .header("User-Agent", "CresoEdit")
        .call()
        .map_err(|err| format!("Download failed ({url}): {err}"))?;
    let mut file =
        File::create(dest).map_err(|err| format!("Failed to create {}: {err}", dest.display()))?;
    let mut reader = response.body_mut().as_reader().take(MAX_ARCHIVE_BYTES + 1);
    let copied = io::copy(&mut reader, &mut file)
        .map_err(|err| format!("Failed while downloading {url}: {err}"))?;
    if copied > MAX_ARCHIVE_BYTES {
        return Err(String::from(
            "Downloaded claude-agent-acp archive exceeded safety size limit.",
        ));
    }
    if copied == 0 {
        return Err(String::from(
            "Downloaded claude-agent-acp archive is empty.",
        ));
    }
    Ok(())
}

/// Extracts `archive_path`, verifies `claude-agent-acp` and its sibling `claude` executable,
/// atomically installs them under `share_parent/claude-agent-acp`, and symlinks
/// `bin_dir/claude-agent-acp`.
pub(super) fn install_from_archive(
    archive_path: &Path,
    asset_name: &str,
    share_parent: &Path,
    bin_dir: &Path,
    staging_root: &Path,
) -> Result<PathBuf, String> {
    let extracted_dir = staging_root.join("extracted");
    fs::create_dir_all(&extracted_dir)
        .map_err(|err| format!("Failed to create extraction directory: {err}"))?;
    extract_archive(archive_path, asset_name, &extracted_dir)?;

    let adapter_bin = extracted_dir.join("claude-agent-acp");
    let bundled_claude = extracted_dir.join("claude");
    if !adapter_bin.is_file() || !bundled_claude.is_file() {
        return Err(String::from(
            "Release archive did not contain both claude-agent-acp and claude executables.",
        ));
    }
    set_executable_permissions(&adapter_bin)?;
    set_executable_permissions(&bundled_claude)?;

    let install_dir = share_parent.join("claude-agent-acp");
    let backup_dir = staging_root.join("previous");
    let had_previous = install_dir.exists();
    if had_previous {
        fs::rename(&install_dir, &backup_dir).map_err(|err| {
            format!(
                "Failed to move previous installation at {}: {err}",
                install_dir.display()
            )
        })?;
    }
    if let Err(err) = fs::rename(&extracted_dir, &install_dir) {
        if had_previous {
            let _ = fs::rename(&backup_dir, &install_dir);
        }
        return Err(format!(
            "Failed to install claude-agent-acp into {}: {err}",
            install_dir.display()
        ));
    }

    let target_bin = install_dir.join("claude-agent-acp");
    let link_path = bin_dir.join("claude-agent-acp");
    replace_symlink(&target_bin, &link_path)?;
    Ok(link_path)
}

fn extract_archive(archive_path: &Path, asset_name: &str, dest_dir: &Path) -> Result<(), String> {
    let path_env = enriched_path_env();
    let output = if asset_name.ends_with(".tar.gz") {
        Command::new("tar")
            .arg("-xzf")
            .arg(archive_path)
            .arg("-C")
            .arg(dest_dir)
            .env("PATH", &path_env)
            .stdin(Stdio::null())
            .output()
            .map_err(|err| format!("Failed to launch tar: {err}"))?
    } else if Path::new(asset_name)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        match Command::new("unzip")
            .arg("-oq")
            .arg(archive_path)
            .arg("-d")
            .arg(dest_dir)
            .env("PATH", &path_env)
            .stdin(Stdio::null())
            .output()
        {
            Ok(out) => out,
            Err(_) => Command::new("tar")
                .arg("-xf")
                .arg(archive_path)
                .arg("-C")
                .arg(dest_dir)
                .env("PATH", &path_env)
                .stdin(Stdio::null())
                .output()
                .map_err(|err| format!("Failed to extract zip archive with unzip or tar: {err}"))?,
        }
    } else {
        return Err(format!("Unsupported archive format: {asset_name}"));
    };

    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail = stderr.trim();
    Err(if detail.is_empty() {
        format!("Archive extraction failed ({})", output.status)
    } else {
        format!("Archive extraction failed: {detail}")
    })
}

fn set_executable_permissions(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))
            .map_err(|err| format!("Failed to mark {} executable: {err}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn replace_symlink(target: &Path, link_path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        let parent = link_path
            .parent()
            .ok_or_else(|| format!("Invalid link path: {}", link_path.display()))?;
        let tmp_link = parent.join(format!(".claude-agent-acp.tmp.{}", std::process::id()));
        let _ = fs::remove_file(&tmp_link);
        std::os::unix::fs::symlink(target, &tmp_link)
            .map_err(|err| format!("Failed to create symlink {}: {err}", tmp_link.display()))?;
        if let Err(err) = fs::rename(&tmp_link, link_path) {
            let _ = fs::remove_file(&tmp_link);
            return Err(format!(
                "Failed to link {} -> {}: {err}",
                link_path.display(),
                target.display()
            ));
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::copy(target, link_path)
            .map(|_| ())
            .map_err(|err| format!("Failed to copy binary to {}: {err}", link_path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_supported_targets_to_release_archives() {
        assert_eq!(
            release_asset_name("macos", "aarch64", false),
            Some("claude-agent-acp-darwin-arm64.zip")
        );
        assert_eq!(
            release_asset_name("macos", "x86_64", false),
            Some("claude-agent-acp-darwin-x64.zip")
        );
        assert_eq!(
            release_asset_name("linux", "x86_64", false),
            Some("claude-agent-acp-linux-x64.tar.gz")
        );
        assert_eq!(
            release_asset_name("linux", "x86_64", true),
            Some("claude-agent-acp-linux-x64-musl.tar.gz")
        );
        assert_eq!(
            release_asset_name("linux", "aarch64", false),
            Some("claude-agent-acp-linux-arm64.tar.gz")
        );
        assert_eq!(release_asset_name("freebsd", "x86_64", false), None);
    }

    #[cfg(unix)]
    #[test]
    fn extracts_and_replaces_standalone_claude_acp_install()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let src_dir = root.path().join("src");
        let share_parent = root.path().join("share");
        let bin_dir = root.path().join("bin");
        fs::create_dir_all(&src_dir)?;
        fs::create_dir_all(&share_parent)?;
        fs::create_dir_all(&bin_dir)?;

        fs::write(
            src_dir.join("claude-agent-acp"),
            "#!/bin/sh\necho 0.117.0\n",
        )?;
        fs::write(src_dir.join("claude"), "#!/bin/sh\necho claude\n")?;
        let archive = root.path().join("claude-agent-acp-linux-x64.tar.gz");
        let status = Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&src_dir)
            .args(["claude-agent-acp", "claude"])
            .status()?;
        assert!(status.success());

        let staging1 = tempfile::tempdir_in(&share_parent)?;
        let installed = install_from_archive(
            &archive,
            "claude-agent-acp-linux-x64.tar.gz",
            &share_parent,
            &bin_dir,
            staging1.path(),
        )?;
        assert_eq!(installed, bin_dir.join("claude-agent-acp"));
        assert!(installed.is_file());
        assert!(share_parent.join("claude-agent-acp/claude").is_file());

        // Re-installing (updating) over an existing directory succeeds cleanly.
        let staging2 = tempfile::tempdir_in(&share_parent)?;
        let updated = install_from_archive(
            &archive,
            "claude-agent-acp-linux-x64.tar.gz",
            &share_parent,
            &bin_dir,
            staging2.path(),
        )?;
        assert_eq!(updated, installed);
        assert_eq!(
            fs::canonicalize(&updated)?,
            fs::canonicalize(share_parent.join("claude-agent-acp/claude-agent-acp"))?
        );
        Ok(())
    }
}
