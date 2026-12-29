//! Read-only provider discovery, profile resolution, and launch-spec assembly.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use creso_agents::{
    ALL_PROVIDERS, AccountProfile, AgentProfilesConfig, ProviderId, SessionLaunchSpec, detect_clis,
    resolve_binary,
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

/// Builds a [`SessionLaunchSpec`] for `cresocli` using shared interactive defaults from
/// `creso-agents`. The mode comes only from `opts`: without one, the chat asks, whatever the
/// app's settings say.
pub(crate) fn resolve_launch_spec(
    opts: &ChatOptions,
    profiles: &AgentProfilesConfig,
    cwd: &Path,
) -> Result<SessionLaunchSpec, String> {
    let provider = opts.provider.unwrap_or(profiles.default_provider);
    if !profiles.is_provider_enabled(provider) {
        return Err(format!(
            "{} is disabled in settings (enable it with `cresocli config provider enable {}`)",
            provider.display_name(),
            provider.as_str()
        ));
    }
    let mode = opts.mode.unwrap_or(ChatMode::Ask);
    if mode == ChatMode::Plan && !has_plan_mode(provider) {
        return Err(no_plan_mode(provider));
    }
    let profile = resolve_profile(profiles, provider, opts.profile.as_deref())?;
    let custom = profiles
        .custom_binaries
        .get(&provider)
        .map(PathBuf::as_path);
    let binary = resolve_binary(provider, custom).ok_or_else(|| {
        format!(
            "{} CLI is not installed (run `cresocli --list-providers` to check)",
            provider.display_name()
        )
    })?;

    let mut spec = SessionLaunchSpec::interactive(
        provider,
        binary,
        profile,
        cwd.to_path_buf(),
        opts.model.clone(),
        profiles,
    );
    spec.approval_mode = mode.approval();
    Ok(spec)
}

#[cfg(test)]
mod tests;
