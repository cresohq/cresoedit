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

use super::detect_cli_after_task;
use crate::{CliTaskEvent, ProviderId};

pub(super) mod publish;

/// Base URL for the latest GitHub Release assets of `claude-agent-acp`.
const CLAUDE_ACP_RELEASE_DOWNLOAD_BASE: &str =
    "https://github.com/agentclientprotocol/claude-agent-acp/releases/latest/download";

/// Detail shown when the standalone `claude` CLI is installed but the ACP adapter is missing.
pub const CLAUDE_CLI_DETECTED_DETAIL: &str =
    "Claude CLI found — install the ACP adapter to connect your existing sign-in";

/// Searches the enriched PATH for the standalone `claude` CLI executable.
pub fn find_standalone_claude_cli() -> Option<PathBuf> {
    creso_core::search_path::enriched_dirs()
        .iter()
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
            let status = detect_cli_after_task(ProviderId::Claude, custom_override.as_deref());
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
    publish::set_executable(&adapter_bin)?;
    publish::set_executable(&bundled_claude)?;

    publish::publish_staged_install(&publish::StagedInstall {
        name: "claude-agent-acp",
        staged_dir: &extracted_dir,
        entry_rel: Path::new("claude-agent-acp"),
        share_parent,
        bin_dir,
        staging_root,
    })
}

fn extract_archive(archive_path: &Path, asset_name: &str, dest_dir: &Path) -> Result<(), String> {
    let path_env = creso_core::search_path::enriched_path();
    let archive_cmd = |program: &str| {
        let mut cmd = Command::new(program);
        creso_core::child_env::sanitize(&mut cmd);
        cmd.env("PATH", &path_env).stdin(Stdio::null());
        cmd
    };
    let output = if asset_name.ends_with(".tar.gz") {
        archive_cmd("tar")
            .arg("-xzf")
            .arg(archive_path)
            .arg("-C")
            .arg(dest_dir)
            .output()
            .map_err(|err| format!("Failed to launch tar: {err}"))?
    } else if Path::new(asset_name)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        match archive_cmd("unzip")
            .arg("-oq")
            .arg(archive_path)
            .arg("-d")
            .arg(dest_dir)
            .output()
        {
            Ok(out) => out,
            Err(_) => archive_cmd("tar")
                .arg("-xf")
                .arg(archive_path)
                .arg("-C")
                .arg(dest_dir)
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

#[cfg(test)]
mod tests;
