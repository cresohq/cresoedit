//! Standalone binary installer and updater for the Claude Code ACP adapter (`claude-agent-acp`).
//!
//! Downloads the official prebuilt release archive from GitHub Releases so Claude Code works
//! without requiring `npm` or `Node.js` on the machine.

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use async_channel::Sender;

use super::detect_cli_after_task;
use super::task_runner::report_not_started;
use crate::{CliTaskEvent, ProviderId};

pub(super) mod publish;
pub(super) mod release;

use super::download_verify::{verify_file_or_delete, verify_sha256};
use release::{forget_latest_release, resolve_release};

/// Detail shown when the standalone `claude` CLI is installed but the ACP adapter is missing.
pub const CLAUDE_CLI_DETECTED_DETAIL: &str =
    "Claude CLI found — install the ACP adapter to connect your existing sign-in";

/// Searches the enriched PATH for the standalone `claude` CLI executable.
pub fn find_standalone_claude_cli() -> Option<PathBuf> {
    let name = super::binary_identity::executable_name("claude");
    creso_core::search_path::enriched_dirs()
        .iter()
        .map(|dir| dir.join(name.as_ref()))
        .find(|candidate| super::is_executable_file(candidate))
}

/// Whether `binary` is the Claude CLI itself (`claude`, or `claude.exe` on Windows) rather than
/// the ACP adapter.
pub(super) fn is_direct_claude_cli(binary: &Path) -> bool {
    binary.file_name().is_some_and(|name| {
        name == "claude"
            || (cfg!(windows)
                && binary.file_stem().is_some_and(|stem| stem == "claude")
                && binary
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")))
    })
}

/// File names of the adapter and its bundled Claude CLI in the release archive.
const ARCHIVE_ENTRIES: (&str, &str) = if cfg!(windows) {
    ("claude-agent-acp.exe", "claude.exe")
} else {
    ("claude-agent-acp", "claude")
};

/// Folder of the standalone install below `home` (`~/.local/share/claude-agent-acp`).
fn standalone_install_dir(home: &Path) -> PathBuf {
    home.join(".local").join("share").join("claude-agent-acp")
}

/// Extra folders searched for the adapter after the search path.
///
/// Windows has no symlinks without extra rights, and a copy of the adapter cannot find the
/// bundled `claude.exe`, so the installer publishes no link there: the adapter is started from
/// its install folder.
pub(super) fn standalone_search_dirs() -> Vec<PathBuf> {
    if cfg!(windows) {
        dirs::home_dir()
            .map(|home| standalone_install_dir(&home))
            .into_iter()
            .collect()
    } else {
        Vec::new()
    }
}

/// Generous download timeout for the standalone archive (~200 MiB).
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

/// Hard upper bound on downloaded archive size (512 MiB).
const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;

/// Spawns a background thread that downloads and installs the standalone `claude-agent-acp`
/// release into `~/.local/share/claude-agent-acp/` and symlinks `~/.local/bin/claude-agent-acp`.
///
/// `installed` is the version an update replaces, `None` for a new install.
pub(super) fn spawn_standalone_install(
    installed: Option<String>,
    custom_override: Option<PathBuf>,
    labels: (&'static str, &'static str),
    tx: Sender<CliTaskEvent>,
) {
    let failed = tx.clone();
    let started = thread::Builder::new()
        .name(String::from("creso-cli-claude-install"))
        .spawn(move || {
            let (ok_prefix, err_prefix) = labels;
            let outcome = run_standalone_install(installed.as_deref(), &tx);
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
    if let Err(err) = started {
        report_not_started(ProviderId::Claude, labels.1, &err, &failed);
    }
}

fn emit_log(tx: &Sender<CliTaskEvent>, line: impl Into<String>) {
    let _ = tx.send_blocking(CliTaskEvent::LogLine {
        provider: ProviderId::Claude,
        line: line.into(),
    });
}

fn run_standalone_install(
    installed: Option<&str>,
    tx: &Sender<CliTaskEvent>,
) -> Result<(), String> {
    let release = resolve_release(installed)?;
    let home = dirs::home_dir()
        .ok_or_else(|| String::from("Could not determine home directory for installation."))?;
    let install_dir = standalone_install_dir(&home);
    let share_parent = install_dir
        .parent()
        .ok_or_else(|| String::from("Invalid installation directory."))?
        .to_owned();
    fs::create_dir_all(&share_parent)
        .map_err(|err| format!("Failed to create {}: {err}", share_parent.display()))?;
    let bin_dir = home.join(".local").join("bin");
    let bin_dir = (!cfg!(windows)).then_some(bin_dir);
    if let Some(bin_dir) = &bin_dir {
        fs::create_dir_all(bin_dir)
            .map_err(|err| format!("Failed to create {}: {err}", bin_dir.display()))?;
    }

    let staging = tempfile::tempdir_in(&share_parent)
        .map_err(|err| format!("Failed to create staging directory: {err}"))?;
    let asset = release.name.as_str();
    let archive_path = staging.path().join(asset);
    let url = release.url.as_str();

    emit_log(
        tx,
        format!(
            "Downloading claude-agent-acp {} from {url}",
            release.version
        ),
    );
    download_to_file(url, &archive_path)
        .and_then(|()| {
            emit_log(tx, format!("Verifying SHA-256 {}…", release.sha256));
            verify_file_or_delete(&archive_path, |file| {
                verify_sha256(file, Some(release.sha256.as_str()))
            })
        })
        .inspect_err(|_| forget_latest_release())?;

    emit_log(tx, format!("Extracting {asset}…"));
    let installed_bin = install_from_archive(
        &archive_path,
        asset,
        &share_parent,
        bin_dir.as_deref(),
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
/// `bin_dir/claude-agent-acp` (no link without a `bin_dir`).
pub(super) fn install_from_archive(
    archive_path: &Path,
    asset_name: &str,
    share_parent: &Path,
    bin_dir: Option<&Path>,
    staging_root: &Path,
) -> Result<PathBuf, String> {
    let extracted_dir = staging_root.join("extracted");
    fs::create_dir_all(&extracted_dir)
        .map_err(|err| format!("Failed to create extraction directory: {err}"))?;
    extract_archive(archive_path, asset_name, &extracted_dir)?;

    let (adapter_name, claude_name) = ARCHIVE_ENTRIES;
    let adapter_bin = extracted_dir.join(adapter_name);
    let bundled_claude = extracted_dir.join(claude_name);
    if !adapter_bin.is_file() || !bundled_claude.is_file() {
        return Err(format!(
            "Release archive did not contain both {adapter_name} and {claude_name}."
        ));
    }
    publish::set_executable(&adapter_bin)?;
    publish::set_executable(&bundled_claude)?;

    publish::publish_staged_install(&publish::StagedInstall {
        name: "claude-agent-acp",
        staged_dir: &extracted_dir,
        entry_rel: Path::new(adapter_name),
        share_parent,
        bin_dir,
        staging_root,
    })
}

fn extract_archive(archive_path: &Path, asset_name: &str, dest_dir: &Path) -> Result<(), String> {
    let path_env = creso_core::search_path::enriched_path();
    let archive_cmd = |program: &OsStr| {
        let mut cmd = Command::new(program);
        creso_core::child_env::sanitize(&mut cmd);
        creso_core::child_env::hide_console(&mut cmd);
        cmd.env("PATH", &path_env).stdin(Stdio::null());
        cmd
    };
    let tar = tar_program();
    let output = if asset_name.ends_with(".tar.gz") {
        archive_cmd(tar.as_os_str())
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
        // Windows' own tar reads zip files; `unzip` there would come from Git or MSYS.
        let unzip = if cfg!(windows) {
            Err(io::Error::from(io::ErrorKind::NotFound))
        } else {
            archive_cmd(OsStr::new("unzip"))
                .arg("-oq")
                .arg(archive_path)
                .arg("-d")
                .arg(dest_dir)
                .output()
        };
        match unzip {
            Ok(out) => out,
            Err(_) => archive_cmd(tar.as_os_str())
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

/// The `tar` that extracts downloaded archives.
///
/// On Windows this is the system's own `tar.exe` (bsdtar, which also reads zip files), by full
/// path: a GNU tar from Git or MSYS earlier in `PATH` reads `C:\…` as a remote `host:path` and
/// fails.
pub(super) fn tar_program() -> PathBuf {
    if cfg!(windows) {
        windows_system_tar(env::var_os("SystemRoot"))
    } else {
        PathBuf::from("tar")
    }
}

/// `System32\tar.exe` below `system_root` (`%SystemRoot%`), or below `C:\Windows` when unset.
fn windows_system_tar(system_root: Option<OsString>) -> PathBuf {
    system_root
        .filter(|root| !root.is_empty())
        .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
        .join("System32")
        .join("tar.exe")
}

#[cfg(test)]
mod tests;
