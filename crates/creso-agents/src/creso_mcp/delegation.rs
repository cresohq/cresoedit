//! Delegation tools of the `cresoedit` MCP server: an agent hands a focused subtask to a subagent
//! on another allowed harness, provider, or profile.
//!
//! Resolve only allowed accounts, validate requests and format results. The UI schedules
//! readiness probes on the background executor and owns the subagent sessions.

use creso_core::agent_delegation::AgentDelegationSettings;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{AccountProfile, AgentProfilesConfig, ProviderId};

mod readiness;
mod tools;

pub use readiness::{start_error, targets_json};
pub use tools::{
    DELEGATION_TOOLS, DelegateRequest, DelegationRequest, TOOL_DELEGATE_TASK,
    TOOL_LIST_DELEGATION_TARGETS, WaitMode, tool_definitions,
};

/// Longest task text in UTF-8 bytes.
pub const MAX_TASK_BYTES: usize = 64 * 1024;
/// Longest short title shown on the subagent block.
pub const MAX_TITLE_CHARS: usize = 80;
/// Longest answer returned to the delegating agent, in UTF-8 bytes.
pub const MAX_ANSWER_BYTES: usize = 64 * 1024;
/// Most changed files listed in a result.
pub const MAX_CHANGED_FILES: usize = 200;

/// Instructions added to the server's `initialize` answer when delegation is on for the chat.
pub const DELEGATION_INSTRUCTIONS: &str = concat!(
    "Use `list_delegation_targets` to check availability, then `delegate_task` with ",
    "a self-contained task and a target id or role. Delegate independent parallel work in ",
    "the background, mechanical work to a `fast` agent, read-only searches to `explore`, ",
    "or a second opinion to a `review` agent from another provider. Do small tasks yourself ",
    "when they only take a few steps. Subagents share the project folder and cannot delegate ",
    "further. Give parallel editors disjoint files. Check each result before relying on it."
);

/// The prompt line that tells a subagent it runs for another agent.
const SUBAGENT_PREAMBLE: &str = concat!(
    "You are a subagent started by another coding agent in CresoEdit. ",
    "Work only on the task below, in the current project folder. ",
    "You cannot delegate to further agents. ",
    "End with a concise final answer that the other agent can act on: what you found or ",
    "changed, and anything left open."
);

/// Whether the user let a chat's agent delegate subtasks (the per-chat switch, saved with it).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatDelegation {
    /// The chat's agent gets no delegation tools.
    #[default]
    Off,
    /// The chat's agent may delegate to the allowed agents.
    On,
}

impl ChatDelegation {
    /// Whether delegation is on.
    #[must_use]
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    /// Whether delegation is off (kept out of the saved chat then).
    #[must_use]
    pub const fn is_off(&self) -> bool {
        matches!(self, Self::Off)
    }
}

impl From<bool> for ChatDelegation {
    fn from(on: bool) -> Self {
        if on { Self::On } else { Self::Off }
    }
}

/// One allowed agent after checking it against the configured providers and profiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTarget {
    /// Stable id the delegating agent names the target by.
    pub id: String,
    /// Provider of the subagent.
    pub provider: ProviderId,
    /// Account profile the subagent signs in with; `None` uses the CLI's own default sign-in.
    pub profile: Option<AccountProfile>,
    /// Model to use; `None` keeps the provider's default.
    pub model: Option<String>,
    /// Role tags (`fast`, `review`).
    pub roles: Vec<String>,
}

impl ResolvedTarget {
    /// `Codex · Work · gpt-5`: which agent runs, as shown on the subagent block.
    #[must_use]
    pub fn label(&self) -> String {
        let mut parts = vec![self.provider.display_name().to_owned()];
        if let Some(profile) = &self.profile {
            parts.push(profile.label.clone());
        }
        if let Some(model) = &self.model {
            parts.push(model.clone());
        }
        parts.join(" · ")
    }
}

/// Builds the id of a target from its provider, profile id, and model.
#[must_use]
pub fn target_id(provider: ProviderId, profile: Option<&str>, model: Option<&str>) -> String {
    let mut id = provider.as_str().to_owned();
    if let Some(profile) = profile {
        id.push(':');
        id.push_str(profile);
    }
    if let Some(model) = model {
        id.push('@');
        id.push_str(model);
    }
    id
}

/// The allowed targets a chat can use now.
///
/// A target whose provider is unknown or turned off, or whose profile no longer exists or
/// belongs to another provider, is left out: a delegated run never falls back to another account.
#[must_use]
pub fn resolve_targets(
    settings: &AgentDelegationSettings,
    profiles: &AgentProfilesConfig,
) -> Vec<ResolvedTarget> {
    let mut resolved: Vec<ResolvedTarget> = Vec::new();
    for target in settings.targets.iter().filter(|target| target.enabled) {
        let Some(provider) = ProviderId::from_stored_key(&target.provider) else {
            continue;
        };
        if !profiles.is_provider_enabled(provider) {
            continue;
        }
        let profile = match target.profile.as_deref() {
            Some(id) => match profiles.profile_by_id(id) {
                Some(profile) if profile.provider == provider => Some(profile.clone()),
                _ => continue,
            },
            None => profiles.active_profile(provider).cloned(),
        };
        let id = target_id(provider, target.profile.as_deref(), target.model.as_deref());
        if resolved.iter().any(|known| known.id == id) {
            continue;
        }
        resolved.push(ResolvedTarget {
            id,
            provider,
            profile,
            model: target.model.clone(),
            roles: target.roles.clone(),
        });
    }
    resolved
}

/// Picks the target a request names, the first with its role, or the first allowed target.
///
/// # Errors
///
/// Returns a message for the agent when nothing is allowed or nothing matches.
pub fn select_target<'a>(
    targets: &'a [ResolvedTarget],
    request: &DelegateRequest,
) -> Result<&'a ResolvedTarget, String> {
    if targets.is_empty() {
        return Err(String::from(
            "No delegation targets are available. The user allows them in Settings → Delegation.",
        ));
    }
    let known = || {
        targets
            .iter()
            .map(|target| target.id.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let available = || {
        targets
            .iter()
            .filter(|target| !request.read_only || target.provider.supports_read_only())
    };
    if let Some(id) = request.target.as_deref() {
        return available()
            .find(|target| {
                target.id == id
                    && request
                        .role
                        .as_ref()
                        .is_none_or(|role| target.roles.contains(role))
            })
            .ok_or_else(|| {
                format!(
                    "Unknown or unsupported target for this task `{id}`. Allowed: {}.",
                    known()
                )
            });
    }
    if let Some(role) = request.role.as_deref() {
        return available()
            .find(|target| target.roles.iter().any(|known| known == role))
            .ok_or_else(|| {
                format!(
                    "No allowed target has the role `{role}`. Allowed: {}.",
                    known()
                )
            });
    }
    available().next().ok_or_else(|| {
        String::from(
            "No delegation targets support this task. Check read_only in list_delegation_targets.",
        )
    })
}

/// The prompt a subagent receives, with optional paths and a read-only reminder.
#[must_use]
pub fn subagent_prompt(request: &DelegateRequest) -> String {
    let mut prompt = SUBAGENT_PREAMBLE.to_owned();
    if request.read_only {
        prompt.push_str("\nThis is a read-only task. Do not edit files or write to the project.");
    }
    if !request.files.is_empty() {
        prompt.push_str("\n\nLook at these paths first:");
        for path in &request.files {
            prompt.push_str("\n- ");
            prompt.push_str(path);
        }
    }
    prompt.push_str("\n\nTask:\n");
    prompt.push_str(&request.task);
    prompt
}

/// How a delegated run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DelegationStatus {
    /// The subagent finished its turn.
    Completed,
    /// The subagent could not start or ended with an error.
    Failed,
    /// The user or the delegating chat stopped it.
    Cancelled,
    /// It ran longer than the time limit.
    TimedOut,
}

impl DelegationStatus {
    /// Stable wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::TimedOut => "timed_out",
        }
    }
}

/// Metadata reported alongside a delegated result. A rejected request has no run id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunDetails {
    /// Chat-scoped handle for subsequent calls.
    pub run_id: u64,
    /// Elapsed time in whole seconds.
    pub duration_seconds: u64,
    /// Tool call titles in order.
    pub tool_calls: Vec<String>,
    /// Usage and cost when reported by the provider.
    pub usage: Option<Value>,
    /// Files also edited by a concurrent subagent of this chat.
    pub overlap: Vec<String>,
    /// Whether writes were disallowed.
    pub read_only: bool,
}

/// Structured result of one `delegate_task` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegationOutcome {
    /// How the run ended.
    pub status: DelegationStatus,
    /// Which agent ran (`Codex · Work · gpt-5`).
    pub agent: String,
    /// Id of the target that ran.
    pub target: String,
    /// The subagent's final answer.
    pub answer: Option<String>,
    /// Project files the subagent changed.
    pub changed_files: Vec<String>,
    /// Why the run failed, was cancelled, or timed out.
    pub error: Option<String>,
    /// Per-run measurements and warnings.
    pub details: RunDetails,
}

impl DelegationOutcome {
    /// A run that could not start or ended without a usable answer.
    #[must_use]
    pub fn failed(target: &ResolvedTarget, error: impl Into<String>) -> Self {
        Self {
            status: DelegationStatus::Failed,
            agent: target.label(),
            target: target.id.clone(),
            answer: None,
            changed_files: Vec::new(),
            error: Some(error.into()),
            details: RunDetails::default(),
        }
    }

    /// A call refused before any agent was picked (delegation off, no match, limit reached).
    #[must_use]
    pub fn rejected(error: impl Into<String>) -> Self {
        Self {
            status: DelegationStatus::Failed,
            agent: String::new(),
            target: String::new(),
            answer: None,
            changed_files: Vec::new(),
            error: Some(error.into()),
            details: RunDetails::default(),
        }
    }

    /// Whether the tool call should be reported as an error.
    #[must_use]
    pub const fn is_error(&self) -> bool {
        !matches!(self.status, DelegationStatus::Completed)
    }

    /// JSON returned to the delegating agent, with the answer and file list capped.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let answer = self
            .answer
            .as_deref()
            .map(|answer| (truncate_bytes(answer, MAX_ANSWER_BYTES), answer.len()));
        let answer_truncated = answer
            .as_ref()
            .is_some_and(|(capped, full)| capped.len() < *full);
        let answer = answer.map(|(capped, _)| capped);
        let mut value = json!({
            "status": self.status.as_str(),
            "agent": self.agent,
            "target": self.target,
            "answer": answer,
            "duration_seconds": self.details.duration_seconds,
            "read_only": self.details.read_only,
        });
        if let Some(object) = value.as_object_mut() {
            if answer_truncated {
                object.insert(String::from("answer_truncated"), json!(true));
            }
            for (key, items) in [
                ("changed_files", &self.changed_files),
                ("tool_calls", &self.details.tool_calls),
                ("overlap", &self.details.overlap),
            ] {
                let shown = items.iter().take(MAX_CHANGED_FILES).collect::<Vec<_>>();
                object.insert(key.to_owned(), json!(shown));
                if items.len() > shown.len() {
                    object.insert(format!("more_{key}"), json!(items.len() - shown.len()));
                }
            }
            if self.details.run_id != 0 {
                object.insert("run_id".to_owned(), json!(self.details.run_id));
            }
            if let Some(usage) = &self.details.usage {
                object.insert("usage".to_owned(), usage.clone());
            }
            if self.details.read_only && !self.changed_files.is_empty() {
                object.insert("read_only_violation".to_owned(), json!(true));
            }
            if let Some(error) = &self.error {
                object.insert(String::from("error"), json!(error));
            }
        }
        value
    }
}

fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned()
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

fn truncate_bytes(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests;
