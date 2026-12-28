//! Pure helpers for in-harness provider/profile/model switching, in-memory history handoff,
//! and usage-limit detection/formatting.
//!
//! No disk writes occur here — `agents.json` stays read-only and `chat_store.rs` is untouched.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use creso_agents::{
    ALL_PROVIDERS, AgentProfilesConfig, ApprovalMode, ChatMessage, ChatMessageRole, ModelInfo,
    ProviderId, SessionLaunchSpec, UsageSnapshot, extract_usage_limit_notice,
    format_account_switch_handoff, format_history_handoff, is_usage_limit_error, resolve_binary,
};

use crate::providers::resolve_profile;

/// Option displayed inside the interactive `/provider`, `/profile`, or `/model` picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PickerOption {
    /// Machine value applied when selected (provider id, profile id, or model id).
    pub(crate) value: String,
    /// Primary label shown in the picker row.
    pub(crate) label: String,
    /// Secondary detail (e.g. `active`, `installed`, `not installed`).
    pub(crate) detail: String,
}

/// Kind of handoff to format for the next prompt after a switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HandoffKind {
    /// Switched to a different provider.
    Provider,
    /// Switched account profile on the same provider.
    Account,
}

/// In-memory conversation history used to hand off context when switching provider or profile.
#[derive(Debug, Default)]
pub(crate) struct HistoryTracker {
    next_id: u64,
    messages: Vec<ChatMessage>,
    pending_handoff: Option<HandoffKind>,
}

impl HistoryTracker {
    /// Records a user message.
    pub(crate) fn record_user(&mut self, text: impl Into<String>) {
        self.push(ChatMessageRole::User, text.into(), None);
    }

    /// Records an assistant reply written by `provider`.
    pub(crate) fn record_assistant(&mut self, provider: ProviderId, text: impl Into<String>) {
        let content = text.into();
        if !content.trim().is_empty() {
            self.push(ChatMessageRole::Assistant, content, Some(provider));
        }
    }

    /// Schedules a history handoff to be prepended to the next prompt sent to the new session.
    pub(crate) const fn mark_handoff(&mut self, kind: HandoffKind) {
        if !self.messages.is_empty() {
            self.pending_handoff = Some(kind);
        }
    }

    /// Formats `user_prompt` for the wire, prepending conversation handoff when a switch occurred.
    pub(crate) fn prepare_wire_prompt(&mut self, user_prompt: &str) -> String {
        let Some(kind) = self.pending_handoff.take() else {
            return user_prompt.to_owned();
        };
        let mut attachments = Vec::new();
        match kind {
            HandoffKind::Provider => {
                format_history_handoff(self.messages.iter(), user_prompt, &[], &mut attachments)
            }
            HandoffKind::Account => {
                format_account_switch_handoff(self.messages.iter(), user_prompt)
            }
        }
    }

    /// Clears all in-memory history (used by `/clear`).
    pub(crate) fn clear(&mut self) {
        self.messages.clear();
        self.pending_handoff = None;
    }

    fn push(&mut self, role: ChatMessageRole, text: String, provider: Option<ProviderId>) {
        self.next_id = self.next_id.saturating_add(1);
        self.messages.push(ChatMessage {
            id: self.next_id,
            role,
            text,
            thinking: String::new(),
            tool_calls: Vec::new(),
            context_chips: Vec::new(),
            checkpoint: None,
            plan: None,
            is_streaming: false,
            created_at_secs: None,
            provider,
        });
    }
}

/// Builds a [`SessionLaunchSpec`] for switching provider/profile/model. The new session starts
/// with the `approval` rules of the chat, never with those of the app's settings.
pub(crate) fn build_switch_spec(
    profiles: &AgentProfilesConfig,
    cwd: &Path,
    provider: ProviderId,
    profile_name: Option<&str>,
    model: Option<String>,
    approval: ApprovalMode,
) -> Result<SessionLaunchSpec, String> {
    if !profiles.is_provider_enabled(provider) {
        return Err(format!(
            "{} is disabled in settings (enable it with `cresocli config provider enable {}`)",
            provider.display_name(),
            provider.as_str()
        ));
    }
    let profile = resolve_profile(profiles, provider, profile_name)?;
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
        model,
        profiles,
    );
    spec.approval_mode = approval;
    Ok(spec)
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
