//! Read-only provider discovery, profile resolution, and what a new chat starts with.

use std::io::{self, Write};
use std::path::PathBuf;

use creso_agents::{
    ALL_PROVIDERS, AccountProfile, AgentProfilesConfig, ProviderId, detect_clis, resolve_binary,
};

use crate::args::ChatOptions;
use crate::chat_settings::{ChatMode, has_plan_mode, no_plan_mode};

/// Detects installed providers and writes a plain-text summary (strictly read-only).
pub(crate) fn list_providers(
    profiles: &AgentProfilesConfig,
    out: &mut dyn Write,
) -> io::Result<()> {
    let statuses = detect_clis(&ALL_PROVIDERS, &profiles.custom_binaries);
    for status in statuses {
        let provider = status.provider;
        let enabled = if profiles.is_provider_enabled(provider) {
            ""
        } else {
            " [disabled]"
        };
        let state = if status.healthy {
            "installed"
        } else if status.is_installed() {
            "unhealthy"
        } else {
            "not installed"
        };
        write!(
            out,
            "{:<12} {:<12} {}{}",
            provider.as_str(),
            provider.display_name(),
            state,
            enabled
        )?;
        if let Some(version) = status.version.as_deref().filter(|v| !v.is_empty()) {
            write!(out, "  version={version}")?;
        }
        if let Some(path) = &status.binary_path {
            write!(out, "  bin={}", path.display())?;
        } else if let Some(detail) = status.detail.as_deref().filter(|d| !d.is_empty()) {
            write!(out, "  ({detail})")?;
        }
        writeln!(out)?;

        let configured = profiles.profiles_for(provider);
        let active_id = profiles.active_profiles.get(&provider).map(String::as_str);
        if !configured.is_empty() {
            write!(out, "  profiles:")?;
            for profile in configured {
                let marker = if Some(profile.id.as_str()) == active_id {
                    "*"
                } else {
                    ""
                };
                write!(out, " {}{} ({})", profile.id, marker, profile.label)?;
            }
            writeln!(out)?;
        }
    }
    Ok(())
}

/// Resolves the requested profile for `provider` without modifying config on disk.
///
/// When `requested` is `Some`, missing or ambiguous profiles always return an error rather than
/// silently falling back to another account.
pub(crate) fn resolve_profile(
    profiles: &AgentProfilesConfig,
    provider: ProviderId,
    requested: Option<&str>,
) -> Result<Option<AccountProfile>, String> {
    let Some(raw) = requested else {
        return Ok(profiles.active_profile(provider).cloned());
    };
    let name = raw.trim();
    if name.is_empty() {
        return Err(String::from("profile name cannot be empty"));
    }

    let provider_profiles = profiles.profiles_for(provider);
    if let Some(exact) = provider_profiles.iter().find(|p| p.id == name) {
        return Ok(Some((*exact).clone()));
    }

    let by_label: Vec<&AccountProfile> = provider_profiles
        .iter()
        .copied()
        .filter(|p| p.label.eq_ignore_ascii_case(name))
        .collect();
    match by_label.as_slice() {
        [only] => Ok(Some((*only).clone())),
        [] => {
            let available: Vec<&str> = provider_profiles.iter().map(|p| p.id.as_str()).collect();
            let list = if available.is_empty() {
                String::from("none")
            } else {
                available.join(", ")
            };
            Err(format!(
                "profile '{name}' not found for {} (available: {list})",
                provider.display_name()
            ))
        }
        many => {
            let ids: Vec<&str> = many.iter().map(|p| p.id.as_str()).collect();
            Err(format!(
                "profile label '{name}' is ambiguous for {} (matches: {})",
                provider.display_name(),
                ids.join(", ")
            ))
        }
    }
}

/// Why the agent does not start, and how to get its CLI.
fn not_installed(provider: ProviderId, on_windows: bool) -> String {
    let name = provider.display_name();
    if !on_windows {
        return format!("{name} CLI is not installed (run `cresocli --list-providers` to check)");
    }
    let command = provider.windows_install_command();
    match command.filter(|command| command.starts_with("irm ")) {
        Some(command) => format!(
            "{name} CLI is not installed. Run `{command}` in PowerShell, then open a new terminal."
        ),
        // The app downloads the adapter and checks it.
        None if command.is_some() => format!(
            "the adapter for {name} (claude-agent-acp) is not installed. Install it in CresoEdit \
             under Settings → Agents, or unpack the Windows archive of {} into \
             `%USERPROFILE%\\.local\\share\\claude-agent-acp`.",
            provider.install_shell_command()
        ),
        None => format!(
            "{name} does not work on Windows: its CLI comes as a script, and CresoEdit starts \
             agents only as `.exe` files."
        ),
    }
}

/// The agent of a new chat and the account it was asked to use. The manager would refuse the same,
/// but only after the chat is on the screen.
pub(crate) fn resolve_start(
    opts: &ChatOptions,
    profiles: &AgentProfilesConfig,
) -> Result<(ProviderId, Option<AccountProfile>), String> {
    let provider = opts.provider.unwrap_or(profiles.default_provider);
    if !profiles.is_provider_enabled(provider) {
        return Err(format!(
            "{} is disabled in settings (enable it with `cresocli config provider enable {}`)",
            provider.display_name(),
            provider.as_str()
        ));
    }
    if opts.mode == Some(ChatMode::Plan) && !has_plan_mode(provider) {
        return Err(no_plan_mode(provider));
    }
    let requested = opts.profile.as_deref();
    let profile = requested.map(|name| resolve_profile(profiles, provider, Some(name)));
    let custom = profiles
        .custom_binaries
        .get(&provider)
        .map(PathBuf::as_path);
    if resolve_binary(provider, custom).is_none() {
        return Err(not_installed(provider, cfg!(windows)));
    }
    Ok((provider, profile.transpose()?.flatten()))
}

#[cfg(test)]
mod tests;
