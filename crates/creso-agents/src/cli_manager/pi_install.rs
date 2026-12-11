//! Standalone installer and updater for the Pi ACP adapter (`pi-acp`).
//!
//! Fetches `pi-acp` and its pure-JavaScript dependency tree directly from the npm registry so Pi
//! works on machines that have `node` (and `pi`) installed without requiring `npm`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::env;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use async_channel::Sender;
use serde::Deserialize;

use super::{detect_cli, enriched_path_env, is_executable_file};
use crate::{CliTaskEvent, ProviderId};

/// Detail shown when the `pi` CLI is installed on `PATH` but `pi-acp` is missing.
pub const PI_CLI_DETECTED_DETAIL: &str =
    "Pi CLI found — install the ACP adapter (pi-acp) to connect it";

const NPM_REGISTRY_BASE: &str = "https://registry.npmjs.org";
const REGISTRY_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_METADATA_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TARBALL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_PACKAGES: usize = 64;

/// Searches the enriched PATH for the standalone `pi` CLI executable.
pub fn find_standalone_pi_cli() -> Option<PathBuf> {
    find_executable_on_enriched_path("pi")
}

fn find_executable_on_enriched_path(name: &str) -> Option<PathBuf> {
    let search_path = enriched_path_env();
    env::split_paths(&search_path)
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable_file(candidate))
}

/// Spawns a background thread that installs or updates `pi-acp` into `~/.local/share/pi-acp/`
/// and symlinks `~/.local/bin/pi-acp`, without requiring `npm`.
pub(super) fn spawn_standalone_install(
    custom_override: Option<PathBuf>,
    labels: (&'static str, &'static str),
    tx: Sender<CliTaskEvent>,
) {
    let _ = thread::Builder::new()
        .name(String::from("creso-cli-pi-install"))
        .spawn(move || {
            let (ok_prefix, err_prefix) = labels;
            let outcome = run_standalone_install(&tx);
            let status = detect_cli(ProviderId::Pi, custom_override.as_deref());
            match outcome {
                Ok(()) => {
                    let ver = status
                        .version
                        .as_deref()
                        .map_or_else(String::new, |v| format!(" ({v})"));
                    let _ = tx.send_blocking(CliTaskEvent::Finished {
                        provider: ProviderId::Pi,
                        success: true,
                        status,
                        message: format!("{ok_prefix} {}{ver}", ProviderId::Pi.display_name()),
                    });
                }
                Err(err) => {
                    emit_log(&tx, err.clone());
                    let _ = tx.send_blocking(CliTaskEvent::Finished {
                        provider: ProviderId::Pi,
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
        provider: ProviderId::Pi,
        line: line.into(),
    });
}

#[derive(Deserialize)]
struct Packument {
    #[serde(default, rename = "dist-tags")]
    dist_tags: BTreeMap<String, String>,
    #[serde(default)]
    versions: BTreeMap<String, PackageVersion>,
}

#[derive(Deserialize)]
struct PackageVersion {
    #[serde(default)]
    dependencies: BTreeMap<String, String>,
    dist: PackageDist,
}

#[derive(Deserialize)]
struct PackageDist {
    tarball: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Semver {
    major: u64,
    minor: u64,
    patch: u64,
}

fn parse_stable_semver(raw: &str) -> Option<Semver> {
    if raw.contains('-') {
        return None;
    }
    let clean = raw.split('+').next().unwrap_or(raw).trim();
    let mut parts = clean.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(Semver {
        major,
        minor,
        patch,
    })
}

fn semver_matches_spec(ver: Semver, spec: &str) -> bool {
    let trimmed = spec.trim();
    if trimmed.is_empty() || trimmed == "*" || trimmed == "latest" {
        return true;
    }
    if let Some(rest) = trimmed.strip_prefix('^')
        && let Some(base) = parse_stable_semver(rest)
    {
        if ver < base {
            return false;
        }
        return if base.major > 0 {
            ver.major == base.major
        } else if base.minor > 0 {
            ver.major == 0 && ver.minor == base.minor
        } else {
            ver.major == 0 && ver.minor == 0 && ver.patch == base.patch
        };
    }
    if let Some(rest) = trimmed.strip_prefix('~')
        && let Some(base) = parse_stable_semver(rest)
    {
        return ver >= base && ver.major == base.major && ver.minor == base.minor;
    }
    if let Some(rest) = trimmed.strip_prefix(">=")
        && let Some(base) = parse_stable_semver(rest)
    {
        return ver >= base;
    }
    let exact = trimmed.strip_prefix('=').unwrap_or(trimmed);
    parse_stable_semver(exact).is_some_and(|base| ver == base)
}

fn pick_matching_version<'a>(
    packument: &'a Packument,
    spec: &str,
) -> Option<(&'a str, &'a PackageVersion)> {
    let trimmed = spec.trim();
    if trimmed == "latest"
        && let Some(tag_ver) = packument.dist_tags.get("latest")
        && let Some((key, pkg)) = packument.versions.get_key_value(tag_ver)
    {
        return Some((key.as_str(), pkg));
    }
    let mut best: Option<(Semver, &str, &PackageVersion)> = None;
    for (ver_str, pkg) in &packument.versions {
        let Some(ver) = parse_stable_semver(ver_str) else {
            continue;
        };
        if !semver_matches_spec(ver, trimmed) {
            continue;
        }
        if best.is_none_or(|(best_ver, _, _)| ver > best_ver) {
            best = Some((ver, ver_str.as_str(), pkg));
        }
    }
    best.map(|(_, ver_str, pkg)| (ver_str, pkg))
}

fn fetch_packument(agent: &ureq::Agent, name: &str) -> Result<Packument, String> {
    let encoded = name.replace('/', "%2f");
    let url = format!("{NPM_REGISTRY_BASE}/{encoded}");
    let mut response = agent
        .get(&url)
        .header("User-Agent", "CresoEdit")
        .header("Accept", "application/vnd.npm.install-v1+json")
        .call()
        .map_err(|err| format!("Registry request failed ({url}): {err}"))?;
    let mut body = String::new();
    response
        .body_mut()
        .as_reader()
        .take(MAX_METADATA_BYTES)
        .read_to_string(&mut body)
        .map_err(|err| format!("Failed reading registry metadata for {name}: {err}"))?;
    serde_json::from_str(&body)
        .map_err(|err| format!("Failed parsing registry metadata for {name}: {err}"))
}

fn download_tarball(agent: &ureq::Agent, url: &str, dest: &Path) -> Result<(), String> {
    let mut response = agent
        .get(url)
        .header("User-Agent", "CresoEdit")
        .call()
        .map_err(|err| format!("Download failed ({url}): {err}"))?;
    let mut file =
        File::create(dest).map_err(|err| format!("Failed to create {}: {err}", dest.display()))?;
    let mut reader = response.body_mut().as_reader().take(MAX_TARBALL_BYTES + 1);
    let copied = io::copy(&mut reader, &mut file)
        .map_err(|err| format!("Failed downloading {url}: {err}"))?;
    if copied == 0 || copied > MAX_TARBALL_BYTES {
        return Err(format!("Downloaded tarball has invalid size: {url}"));
    }
    Ok(())
}

fn extract_npm_tarball(archive: &Path, dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest)
        .map_err(|err| format!("Failed to create {}: {err}", dest.display()))?;
    let mut cmd = Command::new("tar");
    creso_core::child_env::sanitize(&mut cmd);
    let output = cmd
        .arg("-xzf")
        .arg(archive)
        .arg("--strip-components=1")
        .arg("-C")
        .arg(dest)
        .env("PATH", enriched_path_env())
        .stdin(Stdio::null())
        .output()
        .map_err(|err| format!("Failed to launch tar: {err}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(format!(
        "Failed extracting {}: {}",
        archive.display(),
        stderr.trim()
    ))
}

fn run_standalone_install(tx: &Sender<CliTaskEvent>) -> Result<(), String> {
    if find_executable_on_enriched_path("node").is_none() {
        return Err(String::from(
            "Node.js (`node`) is required to run pi-acp — install Node.js first.",
        ));
    }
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
    let app_dir = staging.path().join("app");
    let node_modules = app_dir.join("node_modules");
    fs::create_dir_all(&node_modules)
        .map_err(|err| format!("Failed to create staging node_modules: {err}"))?;

    let meta_agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(REGISTRY_TIMEOUT))
        .build()
        .into();
    let dl_agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(DOWNLOAD_TIMEOUT))
        .build()
        .into();

    let mut queue = VecDeque::from([(String::from("pi-acp"), String::from("latest"))]);
    let mut visited = BTreeSet::new();
    while let Some((name, spec)) = queue.pop_front() {
        if !visited.insert(name.clone()) {
            continue;
        }
        if visited.len() > MAX_PACKAGES {
            return Err(String::from("Dependency resolution exceeded safety limit."));
        }
        let packument = fetch_packument(&meta_agent, &name)?;
        let (version, pkg) = pick_matching_version(&packument, &spec)
            .ok_or_else(|| format!("No registry version of {name} matched {spec}"))?;
        emit_log(tx, format!("Downloading {name}@{version}…"));
        let tgz_path = staging.path().join(format!("pkg-{}.tgz", visited.len()));
        download_tarball(&dl_agent, &pkg.dist.tarball, &tgz_path)?;
        let dest = if name == "pi-acp" {
            app_dir.clone()
        } else {
            node_modules.join(&name)
        };
        extract_npm_tarball(&tgz_path, &dest)?;
        for (dep_name, dep_spec) in &pkg.dependencies {
            if !visited.contains(dep_name) {
                queue.push_back((dep_name.clone(), dep_spec.clone()));
            }
        }
    }

    let entry = app_dir.join("dist").join("index.js");
    if !entry.is_file() {
        return Err(String::from(
            "pi-acp package did not contain dist/index.js.",
        ));
    }
    set_executable(&entry)?;

    let install_dir = share_parent.join("pi-acp");
    let backup_dir = staging.path().join("previous");
    let had_previous = install_dir.exists();
    if had_previous {
        fs::rename(&install_dir, &backup_dir).map_err(|err| {
            format!(
                "Failed to move previous installation at {}: {err}",
                install_dir.display()
            )
        })?;
    }
    if let Err(err) = fs::rename(&app_dir, &install_dir) {
        if had_previous {
            let _ = fs::rename(&backup_dir, &install_dir);
        }
        return Err(format!(
            "Failed to install pi-acp into {}: {err}",
            install_dir.display()
        ));
    }

    let target_bin = install_dir.join("dist").join("index.js");
    let link_path = bin_dir.join("pi-acp");
    replace_symlink(&target_bin, &link_path)?;
    emit_log(tx, format!("Installed {}", link_path.display()));
    if find_standalone_pi_cli().is_none() {
        emit_log(
            tx,
            "Note: `pi` CLI was not found on PATH yet — install pi so pi-acp can start sessions.",
        );
    }
    Ok(())
}

fn set_executable(path: &Path) -> Result<(), String> {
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
        let tmp_link = parent.join(format!(".pi-acp.tmp.{}", std::process::id()));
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
