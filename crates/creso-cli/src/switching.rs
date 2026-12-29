//! The agents, accounts, models, and chats to choose from, and what is told about usage.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use creso_agents::{
    ALL_PROVIDERS, AgentProfilesConfig, ModelInfo, ProviderId, UsageSnapshot,
    extract_usage_limit_notice, is_usage_limit_error, resolve_binary,
};

use crate::client::ChatEntry;

/// Option displayed in a list, for example of `/provider` or `/chats`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PickerOption {
    /// Machine value applied when selected (for example the id of a provider or a chat).
    pub(crate) value: String,
    /// Primary label shown in the picker row.
    pub(crate) label: String,
    /// Secondary detail (e.g. `active`, `installed`, `not installed`).
    pub(crate) detail: String,
}

/// Lists enabled providers for the `/provider` picker.
pub(crate) fn available_provider_entries(
    profiles: &AgentProfilesConfig,
    current: ProviderId,
) -> Vec<PickerOption> {
    ALL_PROVIDERS
        .into_iter()
        .filter(|&provider| profiles.is_provider_enabled(provider))
        .map(|provider| {
            let custom = profiles
                .custom_binaries
                .get(&provider)
                .map(PathBuf::as_path);
            let installed = resolve_binary(provider, custom).is_some();
            let detail = match (provider == current, installed) {
                (true, true) => "current · installed",
                (true, false) => "current · not installed",
                (false, true) => "installed",
                (false, false) => "not installed",
            };
            PickerOption {
                value: provider.as_str().to_owned(),
                label: provider.display_name().to_owned(),
                detail: detail.to_owned(),
            }
        })
        .collect()
}

/// Lists configured profiles for `provider` for the `/profile` picker.
pub(crate) fn available_profile_entries(
    profiles: &AgentProfilesConfig,
    provider: ProviderId,
    current_label: &str,
) -> Vec<PickerOption> {
    profiles
        .profiles_for(provider)
        .into_iter()
        .map(|profile| {
            let detail = if profile.label == current_label {
                format!("{} · current", profile.id)
            } else {
                profile.id.clone()
            };
            PickerOption {
                value: profile.id.clone(),
                label: profile.label.clone(),
                detail,
            }
        })
        .collect()
}

/// Lists reported models for the `/model` picker.
pub(crate) fn available_model_entries(
    models: &[ModelInfo],
    current_model: &str,
) -> Vec<PickerOption> {
    models
        .iter()
        .map(|model| {
            let mut tags = Vec::new();
            if model.id == current_model {
                tags.push("current");
            }
            if model.is_default {
                tags.push("default");
            }
            let detail = if tags.is_empty() {
                model.id.clone()
            } else {
                format!("{} · {}", model.id, tags.join(" · "))
            };
            PickerOption {
                value: model.id.clone(),
                label: model.display_name.clone(),
                detail,
            }
        })
        .collect()
}

/// Lists the saved chats for `/chats`.
pub(crate) fn chat_entries(chats: &[ChatEntry]) -> Vec<PickerOption> {
    let option = |chat: &ChatEntry| {
        let mut detail = chat.provider.display_name().to_owned();
        for (applies, tag) in [
            (chat.is_archived, "archived"),
            (chat.is_working, "working"),
            (chat.is_current, "current"),
        ] {
            if applies {
                let _ = write!(detail, " · {tag}");
            }
        }
        if let Some(age) = chat.age {
            let _ = write!(detail, " · {}", ago(age));
        }
        PickerOption {
            value: chat.id.clone(),
            label: chat.title.clone(),
            detail,
        }
    };
    chats.iter().map(option).collect()
}

/// How long ago something was, in the largest unit that fits.
fn ago(age: Duration) -> String {
    let minutes = age.as_secs() / 60;
    let (count, unit) = match minutes {
        0 => return String::from("just now"),
        1..60 => (minutes, "minute"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural} ago")
}

/// Detects a usage-limit notice in an assistant message or error string.
pub(crate) fn detect_usage_limit(message: &str) -> Option<String> {
    if let Some(notice) = extract_usage_limit_notice(message) {
        return Some(notice.trim().to_owned());
    }
    if is_usage_limit_error(message) {
        return Some(message.trim().to_owned());
    }
    None
}

/// Formats a [`UsageSnapshot`] into a compact plain-text summary for `/usage`.
pub(crate) fn format_usage_summary(snapshot: &UsageSnapshot) -> String {
    let mut parts = Vec::new();
    let total = snapshot.total_tokens();
    if total > 0 {
        if let Some(fill) = snapshot.context_fill_percent() {
            parts.push(format!("tokens: {total} ({fill:.0}% ctx)"));
        } else {
            parts.push(format!("tokens: {total}"));
        }
    }
    for window in &snapshot.quota_windows {
        let mut entry = format!("{}: {:.0}%", window.short_label(), window.used_percent);
        if let Some(reset) = window.reset_at.as_deref().filter(|s| !s.trim().is_empty()) {
            let _ = write!(entry, " (resets {})", reset.trim());
        }
        parts.push(entry);
    }
    if parts.is_empty() {
        String::from("Usage: no quota data reported yet.")
    } else {
        format!("Usage: {}", parts.join(" · "))
    }
}

/// One-line quota badge for the TUI status bar, if any quota windows exist.
pub(crate) fn compact_usage_badge(snapshot: &UsageSnapshot) -> Option<String> {
    let first = snapshot.quota_windows.first()?;
    Some(format!(
        "{} {:.0}%",
        first.short_label(),
        first.used_percent
    ))
}

#[cfg(test)]
mod tests;
