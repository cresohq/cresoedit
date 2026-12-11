//! CLI binary discovery, version probing, in-app installation, updates, and account login flows.

use std::collections::BTreeMap;
use std::env;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use async_channel::Sender;
use serde::Deserialize;
use tracing::{debug, warn};
use wait_timeout::ChildExt;

use crate::{
    ALL_PROVIDERS, AccountProfile, AgentError, AgentProfilesConfig, CliStatus, CliTaskEvent,
    InstallMethod, ModelInfo, ProviderId,
};

/// Maximum time allowed for quick CLI health probes (`--version`, `status`).
const PROBE_TIMEOUT: Duration = Duration::from_secs(6);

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
            ".opencode/bin",
            ".grok/bin",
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
    resolve_override(provider, custom_override).or_else(|| search_enriched_path(provider).path)
}

/// Returns the user's explicit binary (custom path, then the provider's env variable).
fn resolve_override(provider: ProviderId, custom_override: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = custom_override
        && is_executable_file(path)
    {
        return Some(path.to_path_buf());
    }
    env::var(provider.env_override_var())
        .ok()
        .map(PathBuf::from)
        .filter(|candidate| is_executable_file(candidate))
}

fn search_enriched_path(provider: ProviderId) -> binary_identity::BinarySearch {
    let search_path = enriched_path_env();
    binary_identity::search_dirs(provider, env::split_paths(&search_path), is_executable_file)
}

/// Probes a single provider CLI and returns its installation and version status.
pub fn detect_cli(provider: ProviderId, custom_override: Option<&Path>) -> CliStatus {
    let custom_matched = custom_override.is_some_and(is_executable_file);
    if let Some(binary) = resolve_override(provider, custom_override) {
        return probe_detected_cli(provider, Some(binary), custom_matched);
    }
    let search = search_enriched_path(provider);
    let mut status = probe_detected_cli(provider, search.path, false);
    if let (false, Some(skipped)) = (status.is_installed(), search.skipped) {
        status.detail = Some(skipped.to_owned());
    } else if provider == ProviderId::Claude
        && !status.is_installed()
        && find_standalone_claude_cli().is_some()
    {
        status.detail = Some(String::from(CLAUDE_CLI_DETECTED_DETAIL));
    } else if provider == ProviderId::Pi
        && !status.is_installed()
        && find_standalone_pi_cli().is_some()
    {
        status.detail = Some(String::from(PI_CLI_DETECTED_DETAIL));
    }
    status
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
    let (version, healthy, detail) = match probe_cli_version(provider, &binary_path) {
        Ok(version) => {
            let foreign = version
                .as_deref()
                .and_then(|line| binary_identity::foreign_version_detail(provider, line));
            foreign.map_or_else(
                || (version, true, None),
                |foreign| (None, false, Some(foreign.to_owned())),
            )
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

fn probe_cli_version(provider: ProviderId, binary: &Path) -> Result<Option<String>, String> {
    if provider == ProviderId::Pi {
        // pi-acp starts its stdio server even when passed --version.
        return crate::protocol::acp::probe_acp_version(provider, binary, PROBE_TIMEOUT)
            .map_err(|err| err.to_string());
    }

    let output = run_probe_command(binary, &["--version"], &[])?;
    Ok(output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(ToOwned::to_owned))
}

mod binary_identity;
mod claude_install;
#[cfg(test)]
mod detection_tests;
mod login_input;
mod pi_install;
mod update_check;
mod update_command;

use claude_install::is_direct_claude_cli;
use update_check::enrich_update_availability;

pub use claude_install::{CLAUDE_CLI_DETECTED_DETAIL, find_standalone_claude_cli};
pub use login_input::AccountLogin;
pub use pi_install::{PI_CLI_DETECTED_DETAIL, find_standalone_pi_cli};
pub use update_command::{infer_install_method, update_shell_command};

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

/// Spawns an asynchronous background thread that installs `provider` via its official standalone
/// installer, streaming live log output and final re-probed status via `tx`.
pub fn spawn_install_cli(
    provider: ProviderId,
    custom_override: Option<PathBuf>,
    tx: Sender<CliTaskEvent>,
) {
    if provider == ProviderId::Claude {
        claude_install::spawn_standalone_install(
            custom_override,
            ("Installed", "Install failed"),
            tx,
        );
        return;
    }
    if provider == ProviderId::Pi {
        pi_install::spawn_standalone_install(custom_override, ("Installed", "Install failed"), tx);
        return;
    }
    let command = provider.install_shell_command().to_owned();
    let _ = spawn_streaming_shell_task(
        provider,
        command,
        Vec::new(),
        custom_override,
        ("Installed", "Install failed"),
        None,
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
    if provider == ProviderId::Claude
        && current_status.and_then(|s| s.install_method) != Some(InstallMethod::Npm)
    {
        claude_install::spawn_standalone_install(custom_override, ("Updated", "Update failed"), tx);
        return;
    }
    if provider == ProviderId::Pi
        && current_status.and_then(|s| s.install_method) != Some(InstallMethod::Npm)
    {
        pi_install::spawn_standalone_install(custom_override, ("Updated", "Update failed"), tx);
        return;
    }
    let command = update_shell_command(provider, current_status);
    let _ = spawn_streaming_shell_task(
        provider,
        command,
        Vec::new(),
        custom_override,
        ("Updated", "Update failed"),
        None,
        tx,
    );
}

/// Spawns the provider's native account login or account switch flow in the background.
///
/// # Errors
///
/// Returns an error when the provider requires a separate terminal or the worker cannot start.
pub fn spawn_account_login(
    provider: ProviderId,
    binary_path: &Path,
    profile: Option<&AccountProfile>,
    custom_override: Option<PathBuf>,
    tx: Sender<CliTaskEvent>,
) -> Result<AccountLogin, AgentError> {
    let env_overrides = AgentProfilesConfig::env_overrides_for_profile(profile);
    let quoted = shell_quote(&binary_path.display().to_string());
    let command = match provider {
        ProviderId::Antigravity => format!("exec {quoted} acp --login"),
        ProviderId::Claude if is_direct_claude_cli(binary_path) => format!("{quoted} auth login"),
        ProviderId::Claude => format!("{quoted} --cli auth login"),
        ProviderId::Codex | ProviderId::Cursor | ProviderId::Copilot => format!("{quoted} login"),
        ProviderId::Grok => format!("{quoted} login || {quoted} login --device-auth"),
        ProviderId::OpenCode | ProviderId::Pi | ProviderId::Qwen => {
            return Err(AgentError::Unsupported(terminal_login_message(
                provider,
                &env_overrides,
            )));
        }
    };
    let (login, input) = if provider == ProviderId::Antigravity {
        let (sender, receiver) = async_channel::bounded(1);
        (AccountLogin::Code(sender), Some(receiver))
    } else {
        (AccountLogin::Browser, None)
    };
    spawn_streaming_shell_task(
        provider,
        command,
        env_overrides,
        custom_override,
        (
            "Account authentication finished",
            "Account authentication failed",
        ),
        input,
        tx,
    )?;
    Ok(login)
}

/// Explains how to sign in from a terminal, naming the profile directory for isolated accounts.
fn terminal_login_message(provider: ProviderId, env_overrides: &[(String, String)]) -> String {
    let hint = provider.terminal_login_hint().unwrap_or_default();
    match env_overrides.first() {
        Some((var, dir)) => format!(
            "{hint} For this account, start it with {var}={} in front.",
            shell_quote(dir)
        ),
        None => hint.to_owned(),
    }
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
            let args: &[&str] = if is_direct_claude_cli(binary_path) {
                &["auth", "status"]
            } else {
                &["--cli", "auth", "status"]
            };
            let output = run_probe_with_exit(binary_path, args, &env, Some(1))?;
            parse_claude_account_hint(&output)
        }
        ProviderId::Antigravity
        | ProviderId::OpenCode
        | ProviderId::Pi
        | ProviderId::Copilot
        | ProviderId::Qwen
        | ProviderId::Grok => Ok(None),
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
    labels: (&'static str, &'static str),
    input: Option<async_channel::Receiver<String>>,
    tx: Sender<CliTaskEvent>,
) -> std::io::Result<()> {
    thread::Builder::new()
        .name(format!("creso-cli-{}", provider.as_str()))
        .spawn(move || {
            let (ok_prefix, err_prefix) = labels;
            let _ = tx.send_blocking(CliTaskEvent::LogLine {
                provider,
                line: format!("$ {shell_command}"),
            });

            let mut cmd = build_cli_command(
                Path::new("/bin/sh"),
                &["-c", &shell_command],
                input.is_some(),
                &env_overrides,
            );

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

            let wait_result = match input.as_ref() {
                Some(input) => login_input::wait_for_login(&mut child, input),
                None => child.wait(),
            };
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
        })
        .map(|_| ())
}

fn build_cli_command(
    program: &Path,
    args: &[&str],
    piped_stdin: bool,
    env_overrides: &[(String, String)],
) -> Command {
    let mut cmd = Command::new(program);
    creso_core::child_env::sanitize(&mut cmd);
    cmd.args(args)
        .env("PATH", enriched_path_env())
        .stdin(if piped_stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env_overrides {
        cmd.env(k, v);
    }
    cmd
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
    let mut cmd = build_cli_command(binary, args, false, env_overrides);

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
mod tests;
