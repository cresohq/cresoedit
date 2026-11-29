//! CLI binary discovery, version probing, in-app installation, updates, and account login flows.

use std::collections::BTreeMap;
use std::env;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use async_channel::Sender;
use serde::Deserialize;
use tracing::{debug, warn};
use wait_timeout::ChildExt;

use crate::{
    ALL_PROVIDERS, AccountProfile, AgentProfilesConfig, CliStatus, CliTaskEvent, InstallMethod,
    ModelInfo, ProviderId,
};

/// Maximum time allowed for quick CLI health probes (`--version`, `status`).
const PROBE_TIMEOUT: Duration = Duration::from_secs(6);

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

/// Builds a PATH string enriched with standard macOS / Unix CLI install locations so GUI-launched
/// CresoEdit reliably discovers `~/.local/bin`, Homebrew, npm global bins, and Cargo bins.
pub fn enriched_path_env() -> String {
    let mut dirs_list: Vec<PathBuf> = Vec::new();
    if let Some(home) = dirs::home_dir() {
        for rel in [
            ".local/bin",
            ".npm-global/bin",
            ".volta/bin",
            ".bun/bin",
            ".cargo/bin",
            ".antigravity/bin",
            "bin",
        ] {
            let candidate = home.join(rel);
            if candidate.is_dir() {
                dirs_list.push(candidate);
            }
        }
    }
    for system_dir in [
        "/opt/homebrew/bin",
        "/opt/homebrew/sbin",
        "/usr/local/bin",
        "/usr/bin",
        "/bin",
    ] {
        let candidate = PathBuf::from(system_dir);
        if candidate.is_dir() && !dirs_list.contains(&candidate) {
            dirs_list.push(candidate);
        }
    }
    if let Some(existing) = env::var_os("PATH") {
        for dir in env::split_paths(&existing) {
            if !dir.as_os_str().is_empty() && !dirs_list.contains(&dir) {
                dirs_list.push(dir);
            }
        }
    }
    env::join_paths(&dirs_list).map_or_else(
        |_| env::var("PATH").unwrap_or_default(),
        |joined| joined.to_string_lossy().into_owned(),
    )
}

/// Resolves a provider binary path from custom overrides, environment variable, or enriched PATH.
pub fn resolve_binary(provider: ProviderId, custom_override: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = custom_override
        && is_executable_file(path)
    {
        return Some(path.to_path_buf());
    }
    if let Ok(env_path) = env::var(provider.env_override_var()) {
        let candidate = PathBuf::from(env_path);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }

    let search_path = enriched_path_env();
    for dir in env::split_paths(&search_path) {
        for name in provider.binary_names() {
            let candidate = dir.join(name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

/// Infers how a CLI binary was installed based on its canonical path.
pub fn infer_install_method(path: &Path, is_custom: bool) -> InstallMethod {
    if is_custom {
        return InstallMethod::Custom;
    }
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let text = resolved.to_string_lossy();
    if text.contains("node_modules") {
        InstallMethod::Npm
    } else if text.contains("/opt/homebrew/")
        || text.contains("/Cellar/")
        || text.contains("/Caskroom/")
    {
        InstallMethod::Homebrew
    } else if text.contains(".npm") || text.contains(".nvm") {
        InstallMethod::Npm
    } else {
        InstallMethod::Standalone
    }
}

/// Probes a single provider CLI and returns its installation and version status.
pub fn detect_cli(provider: ProviderId, custom_override: Option<&Path>) -> CliStatus {
    let custom_matched = custom_override.is_some_and(is_executable_file);
    probe_detected_cli(
        provider,
        resolve_binary(provider, custom_override),
        custom_matched,
    )
}

fn probe_detected_cli(
    provider: ProviderId,
    binary_path: Option<PathBuf>,
    custom_matched: bool,
) -> CliStatus {
    let Some(binary_path) = binary_path else {
        return CliStatus {
            provider,
            binary_path: None,
            version: None,
            latest_version: None,
            update_available: None,
            install_method: None,
            healthy: false,
            detail: Some(String::from("Not installed")),
        };
    };

    let install_method = Some(infer_install_method(&binary_path, custom_matched));
    let (version, healthy, detail) = match run_probe_command(&binary_path, &["--version"], &[]) {
        Ok(output) => {
            let first_line = output
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(ToOwned::to_owned);
            (first_line, true, None)
        }
        Err(err) => (None, false, Some(err)),
    };

    let mut status = CliStatus {
        provider,
        binary_path: Some(binary_path),
        version,
        latest_version: None,
        update_available: None,
        install_method,
        healthy,
        detail,
    };
    if status.healthy {
        enrich_update_availability(&mut status);
    }
    status
}

#[cfg(test)]
mod detection_tests;

/// Probes all built-in CLI providers in order.
pub fn detect_all_clis(custom_binaries: &BTreeMap<ProviderId, PathBuf>) -> Vec<CliStatus> {
    ALL_PROVIDERS
        .into_iter()
        .map(|provider| {
            detect_cli(
                provider,
                custom_binaries.get(&provider).map(PathBuf::as_path),
            )
        })
        .collect()
}

/// Returns the shell command that will be executed to update `provider` given its current status.
pub fn update_shell_command(provider: ProviderId, status: Option<&CliStatus>) -> String {
    match provider {
        ProviderId::Antigravity | ProviderId::Cursor => {
            status.and_then(|s| s.binary_path.as_ref()).map_or_else(
                || provider.install_shell_command().to_owned(),
                |bin| format!("{} update", shell_quote(&bin.display().to_string())),
            )
        }
        ProviderId::Claude => status
            .filter(|s| s.install_method == Some(InstallMethod::Npm))
            .and_then(|s| s.binary_path.as_deref())
            .and_then(Path::parent)
            .filter(|bin| bin.ends_with("bin"))
            .and_then(Path::parent)
            .map_or_else(
                || provider.install_shell_command().to_owned(),
                |prefix| {
                    format!(
                        "npm install -g --prefix {} @agentclientprotocol/claude-agent-acp",
                        shell_quote(&prefix.display().to_string())
                    )
                },
            ),
        ProviderId::Codex => match status.and_then(|s| s.install_method) {
            Some(InstallMethod::Homebrew) => String::from("brew upgrade --cask codex"),
            Some(InstallMethod::Npm) => String::from("npm update -g @openai/codex"),
            Some(InstallMethod::Standalone | InstallMethod::Custom) | None => {
                status.and_then(|s| s.binary_path.as_ref()).map_or_else(
                    || provider.install_shell_command().to_owned(),
                    |bin| format!("{} update", shell_quote(&bin.display().to_string())),
                )
            }
        },
    }
}

/// Spawns an asynchronous background thread that installs `provider` via its official standalone
/// installer, streaming live log output and final re-probed status via `tx`.
pub fn spawn_install_cli(
    provider: ProviderId,
    custom_override: Option<PathBuf>,
    tx: Sender<CliTaskEvent>,
) {
    let command = provider.install_shell_command().to_owned();
    spawn_streaming_shell_task(
        provider,
        command,
        Vec::new(),
        custom_override,
        "Installed",
        "Install failed",
        tx,
    );
}

/// Spawns an asynchronous background thread that updates `provider` and streams live logs via `tx`.
pub fn spawn_update_cli(
    provider: ProviderId,
    current_status: Option<&CliStatus>,
    custom_override: Option<PathBuf>,
    tx: Sender<CliTaskEvent>,
) {
    let command = update_shell_command(provider, current_status);
    spawn_streaming_shell_task(
        provider,
        command,
        Vec::new(),
        custom_override,
        "Updated",
        "Update failed",
        tx,
    );
}

/// Spawns the provider's native account login / account switch flow in the background (which opens
/// the system browser for OAuth authentication).
pub fn spawn_account_login(
    provider: ProviderId,
    binary_path: &Path,
    profile: Option<&AccountProfile>,
    custom_override: Option<PathBuf>,
    tx: Sender<CliTaskEvent>,
) {
    let env_overrides = AgentProfilesConfig::env_overrides_for_profile(profile);
    let quoted = shell_quote(&binary_path.display().to_string());
    let command = match provider {
        ProviderId::Antigravity => format!("{quoted} acp --login"),
        ProviderId::Claude => format!("{quoted} --cli auth login"),
        ProviderId::Codex | ProviderId::Cursor => format!("{quoted} login"),
    };
    spawn_streaming_shell_task(
        provider,
        command,
        env_overrides,
        custom_override,
        "Account authentication finished",
        "Account authentication failed",
        tx,
    );
}

/// Probes the signed-in account identity for a provider and profile.
///
/// # Errors
///
/// Returns an error when the CLI probe fails.
pub fn probe_account_hint(
    provider: ProviderId,
    binary_path: &Path,
    profile: &AccountProfile,
    cwd: &Path,
) -> Result<Option<String>, String> {
    match provider {
        ProviderId::Cursor => {
            let env = AgentProfilesConfig::env_overrides_for_profile(Some(profile));
            let out = run_probe_command(binary_path, &["status"], &env)?;
            Ok(parse_account_hint_line(&out))
        }
        ProviderId::Codex => {
            crate::protocol::codex::probe_codex_account_once(binary_path, profile, cwd)
                .map_err(|err| err.to_string())
        }
        ProviderId::Claude => {
            let env = AgentProfilesConfig::env_overrides_for_profile(Some(profile));
            let output =
                run_probe_with_exit(binary_path, &["--cli", "auth", "status"], &env, Some(1))?;
            parse_claude_account_hint(&output)
        }
        ProviderId::Antigravity => Ok(None),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeAuthStatus {
    logged_in: bool,
    email: Option<String>,
    subscription_type: Option<String>,
    auth_method: Option<String>,
}

fn parse_claude_account_hint(output: &str) -> Result<Option<String>, String> {
    let account: ClaudeAuthStatus =
        serde_json::from_str(output).map_err(|err| format!("Claude auth status: {err}"))?;
    Ok(account
        .logged_in
        .then(|| {
            [
                account.email,
                account.subscription_type,
                account.auth_method,
            ]
            .into_iter()
            .flatten()
            .find(|value| !value.trim().is_empty())
        })
        .flatten())
}

/// Queries available models from `agent models` as a supplement when Cursor ACP doesn't return
/// model options yet.
pub fn probe_cursor_models(binary_path: &Path, profile: Option<&AccountProfile>) -> Vec<ModelInfo> {
    let env_overrides = AgentProfilesConfig::env_overrides_for_profile(profile);
    let Ok(output) = run_probe_command(binary_path, &["models"], &env_overrides) else {
        return Vec::new();
    };
    parse_models_table(&output)
}

fn spawn_streaming_shell_task(
    provider: ProviderId,
    shell_command: String,
    env_overrides: Vec<(String, String)>,
    custom_override: Option<PathBuf>,
    ok_prefix: &'static str,
    err_prefix: &'static str,
    tx: Sender<CliTaskEvent>,
) {
    let _ = thread::Builder::new()
        .name(format!("creso-cli-{}", provider.as_str()))
        .spawn(move || {
            let _ = tx.send_blocking(CliTaskEvent::LogLine {
                provider,
                line: format!("$ {shell_command}"),
            });

            let mut cmd = Command::new("/bin/sh");
            cmd.arg("-c")
                .arg(&shell_command)
                .env("PATH", enriched_path_env())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            for (k, v) in &env_overrides {
                cmd.env(k, v);
            }

            let mut child = match cmd.spawn() {
                Ok(child) => child,
                Err(err) => {
                    let status = detect_cli(provider, custom_override.as_deref());
                    let _ = tx.send_blocking(CliTaskEvent::Finished {
                        provider,
                        success: false,
                        status,
                        message: format!("{err_prefix}: {err}"),
                    });
                    return;
                }
            };

            let stdout_handle = child.stdout.take().map(|stdout| {
                let tx_out = tx.clone();
                thread::spawn(move || {
                    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                        let _ = tx_out.send_blocking(CliTaskEvent::LogLine { provider, line });
                    }
                })
            });
            let stderr_handle = child.stderr.take().map(|stderr| {
                let tx_err = tx.clone();
                thread::spawn(move || {
                    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                        let _ = tx_err.send_blocking(CliTaskEvent::LogLine { provider, line });
                    }
                })
            });

            let wait_result = child.wait();
            if let Some(handle) = stdout_handle {
                let _ = handle.join();
            }
            if let Some(handle) = stderr_handle {
                let _ = handle.join();
            }

            let status = detect_cli(provider, custom_override.as_deref());
            match wait_result {
                Ok(exit) if exit.success() => {
                    let ver = status
                        .version
                        .as_deref()
                        .map_or_else(String::new, |v| format!(" ({v})"));
                    let _ = tx.send_blocking(CliTaskEvent::Finished {
                        provider,
                        success: true,
                        status,
                        message: format!("{ok_prefix} {}{ver}", provider.display_name()),
                    });
                }
                Ok(exit) => {
                    let code = exit
                        .code()
                        .map_or_else(|| String::from("signal"), |c| format!("exit {c}"));
                    let _ = tx.send_blocking(CliTaskEvent::Finished {
                        provider,
                        success: false,
                        status,
                        message: format!("{err_prefix} ({code})"),
                    });
                }
                Err(err) => {
                    let _ = tx.send_blocking(CliTaskEvent::Finished {
                        provider,
                        success: false,
                        status,
                        message: format!("{err_prefix}: {err}"),
                    });
                }
            }
        });
}

fn run_probe_command(
    binary: &Path,
    args: &[&str],
    env_overrides: &[(String, String)],
) -> Result<String, String> {
    run_probe_with_exit(binary, args, env_overrides, None)
}

fn run_probe_with_exit(
    binary: &Path,
    args: &[&str],
    env_overrides: &[(String, String)],
    accepted_exit: Option<i32>,
) -> Result<String, String> {
    let mut cmd = Command::new(binary);
    cmd.args(args)
        .env("PATH", enriched_path_env())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env_overrides {
        cmd.env(k, v);
    }

    let mut child = cmd
        .spawn()
        .map_err(|err| format!("failed to launch {}: {err}", binary.display()))?;

    match child.wait_timeout(PROBE_TIMEOUT) {
        Ok(Some(status)) => {
            let output = child
                .wait_with_output()
                .map_err(|err| format!("failed to read output: {err}"))?;
            let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            if status.success() || accepted_exit.is_some_and(|code| status.code() == Some(code)) {
                Ok(if stdout.trim().is_empty() {
                    stderr
                } else {
                    stdout
                })
            } else {
                let err_line = stderr
                    .lines()
                    .chain(stdout.lines())
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("non-zero exit");
                debug!(binary = %binary.display(), args = ?args, err = err_line, "CLI probe failed");
                Err(err_line.to_owned())
            }
        }
        Ok(None) => {
            let _ = child.kill();
            let _ = child.wait();
            warn!(binary = %binary.display(), "CLI probe timed out");
            Err(String::from("Timed out"))
        }
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(format!("probe error: {err}"))
        }
    }
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn shell_quote(raw: &str) -> String {
    let escaped = raw.replace('\'', "'\\''");
    format!("'{escaped}'")
}

fn parse_account_hint_line(output: &str) -> Option<String> {
    let line = output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let lower = line.to_ascii_lowercase();
    if lower.contains("not logged") || lower.contains("not signed") || lower.contains("logged out")
    {
        return None;
    }
    let cleaned = line.trim_start_matches(['✓', '✔', '•', '*', ' ']).trim();
    let stripped = strip_case_insensitive_prefix(cleaned, "logged in as ")
        .or_else(|| strip_case_insensitive_prefix(cleaned, "signed in as "))
        .or_else(|| strip_case_insensitive_prefix(cleaned, "authenticated as "))
        .unwrap_or(cleaned)
        .trim();
    if stripped.is_empty() {
        None
    } else {
        Some(stripped.to_owned())
    }
}

fn strip_case_insensitive_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        text.get(prefix.len()..)
    } else {
        None
    }
}

fn enrich_update_availability(status: &mut CliStatus) {
    let Some(binary) = status.binary_path.as_deref() else {
        return;
    };
    let outcome = match status.provider {
        ProviderId::Cursor => probe_cursor_update(binary),
        ProviderId::Antigravity => probe_antigravity_update(status.version.as_deref()),
        ProviderId::Codex => probe_codex_update(status.version.as_deref()),
        ProviderId::Claude => probe_claude_update(status.version.as_deref()),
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

fn probe_claude_update(current_version: Option<&str>) -> Result<UpdateCheck, String> {
    let body = http_get_text(CLAUDE_ACP_LATEST_URL)?;
    let manifest: VersionManifest =
        serde_json::from_str(&body).map_err(|err| format!("Claude ACP manifest: {err}"))?;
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
fn normalize_version_token(raw: &str) -> Option<&str> {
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
        .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-' && c != '_');
    if candidate.is_empty() {
        None
    } else {
        Some(candidate)
    }
}

/// Returns `true` when `latest` is strictly newer than `current`.
fn version_is_newer(latest: &str, current: &str) -> bool {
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

fn parse_models_table(output: &str) -> Vec<ModelInfo> {
    let mut models = Vec::new();
    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with("Available")
            || line.starts_with("---")
            || line.starts_with("Tip:")
        {
            continue;
        }
        let is_default = line.contains("(default)") || line.contains("(current)");
        let cleaned = line
            .trim_start_matches(['*', '-', '•', ' '])
            .replace("(default)", "")
            .replace("(current)", "");
        let mut parts = cleaned.splitn(2, " - ");
        let id = parts.next().map_or_default(str::trim);
        if id.is_empty() || id.contains(' ') {
            continue;
        }
        let display_name = parts
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id)
            .to_owned();
        models.push(ModelInfo {
            id: id.to_owned(),
            display_name,
            description: None,
            is_default,
        });
    }
    models
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infers_install_methods_from_path() {
        assert_eq!(
            infer_install_method(Path::new("/opt/homebrew/bin/codex"), false),
            InstallMethod::Homebrew
        );
        assert_eq!(
            infer_install_method(
                Path::new("/Users/test/.npm-global/lib/node_modules/@openai/codex/bin/codex"),
                false
            ),
            InstallMethod::Npm
        );
        assert_eq!(
            infer_install_method(Path::new("/Users/test/.local/bin/agy"), false),
            InstallMethod::Standalone
        );
        assert_eq!(
            infer_install_method(Path::new("/custom/path/agy"), true),
            InstallMethod::Custom
        );
    }

    #[test]
    fn parses_cursor_models_output() {
        let sample = "\
Available models
auto - Auto (default)
claude-4.5-sonnet - Claude 4.5 Sonnet (current)
gpt-5 - GPT-5
";
        let models = parse_models_table(sample);
        assert_eq!(models.len(), 3);
        assert_eq!(models.first().map(|m| m.id.as_str()), Some("auto"));
        assert_eq!(models.first().map(|m| m.is_default), Some(true));
        assert_eq!(
            models.get(1).map(|m| m.display_name.as_str()),
            Some("Claude 4.5 Sonnet")
        );
    }

    #[test]
    fn chooses_expected_codex_update_commands() {
        let brew_status = CliStatus {
            provider: ProviderId::Codex,
            binary_path: Some(PathBuf::from("/opt/homebrew/bin/codex")),
            version: Some(String::from("0.1.0")),
            latest_version: None,
            update_available: None,
            install_method: Some(InstallMethod::Homebrew),
            healthy: true,
            detail: None,
        };
        assert_eq!(
            update_shell_command(ProviderId::Codex, Some(&brew_status)),
            "brew upgrade --cask codex"
        );

        let npm_status = CliStatus {
            install_method: Some(InstallMethod::Npm),
            ..brew_status.clone()
        };
        assert_eq!(
            update_shell_command(ProviderId::Codex, Some(&npm_status)),
            "npm update -g @openai/codex"
        );

        let standalone = CliStatus {
            binary_path: Some(PathBuf::from("/Users/test/.local/bin/codex")),
            install_method: Some(InstallMethod::Standalone),
            ..brew_status
        };
        assert_eq!(
            update_shell_command(ProviderId::Codex, Some(&standalone)),
            "'/Users/test/.local/bin/codex' update"
        );
    }

    #[test]
    fn reads_claude_account_status() -> Result<(), String> {
        assert_eq!(
            parse_claude_account_hint(
                r#"{"loggedIn":true,"email":"dev@example.com","authMethod":"claude.ai"}"#,
            )?
            .as_deref(),
            Some("dev@example.com"),
        );
        assert_eq!(
            parse_claude_account_hint(r#"{"loggedIn":false,"authMethod":"none"}"#)?,
            None,
        );
        assert!(parse_claude_account_hint("CLI error").is_err());
        Ok(())
    }

    #[test]
    fn cleans_account_hint_prefixes() {
        assert_eq!(
            parse_account_hint_line("✓ Logged in as user@example.com\n"),
            Some(String::from("user@example.com"))
        );
        assert_eq!(
            parse_account_hint_line("Signed in as Alice"),
            Some(String::from("Alice"))
        );
        assert_eq!(parse_account_hint_line("Not logged in"), None);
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
}
