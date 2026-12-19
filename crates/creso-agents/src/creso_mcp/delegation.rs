//! Delegation tools of the `cresoedit` MCP server: an agent hands a focused subtask to a subagent
//! on another allowed harness, provider, or profile.
//!
//! Everything here is pure: resolving the user's allowlist against the configured providers and
//! profiles (never falling back to an unlisted account), parsing a `delegate_task` call, picking a
//! target by id or role, and formatting the structured result. Running the subagent is the UI
//! layer's job.

use creso_core::agent_delegation::AgentDelegationSettings;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{AccountProfile, AgentProfilesConfig, ProviderId};

/// Tool listing the agents a chat may delegate to.
pub const TOOL_LIST_DELEGATION_TARGETS: &str = "list_delegation_targets";

/// Tool running one subtask on an allowed agent and returning its result.
pub const TOOL_DELEGATE_TASK: &str = "delegate_task";

/// Every delegation tool.
pub const DELEGATION_TOOLS: &[&str] = &[TOOL_LIST_DELEGATION_TARGETS, TOOL_DELEGATE_TASK];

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
    "This chat may delegate focused subtasks to other agents the user allowed. ",
    "Call `list_delegation_targets` to see them with their role tags (for example `fast` or ",
    "`review`), then `delegate_task` with a self-contained task and either a `target` id or a ",
    "`role`. The subagent works in the same project folder with the same permissions as this ",
    "chat and cannot delegate further. Delegate only work that saves time or tokens, such as ",
    "reviews, searches, or small isolated edits, and check its result before relying on it."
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
    for target in &settings.targets {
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

/// One `delegate_task` call after checking its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegateRequest {
    /// Full, self-contained task for the subagent.
    pub task: String,
    /// Short title shown on the subagent block.
    pub title: String,
    /// Target id from `list_delegation_targets`.
    pub target: Option<String>,
    /// Role tag to pick a target by.
    pub role: Option<String>,
}

impl DelegateRequest {
    /// Reads the arguments of a `delegate_task` call.
    ///
    /// # Errors
    ///
    /// Returns a message for the agent when the task is missing, empty, or too long.
    pub fn parse(arguments: &Value) -> Result<Self, String> {
        let task = arguments
            .get("task")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|task| !task.is_empty())
            .ok_or_else(|| String::from("`task` is required and must not be empty."))?;
        if task.len() > MAX_TASK_BYTES {
            return Err(format!(
                "`task` is longer than {} KiB.",
                MAX_TASK_BYTES / 1024
            ));
        }
        let text = |key: &str| {
            arguments
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        let title = text("title").unwrap_or_else(|| first_line(task));
        Ok(Self {
            task: task.to_owned(),
            title: truncate_chars(&title, MAX_TITLE_CHARS),
            target: text("target"),
            role: text("role").map(|role| role.to_lowercase()),
        })
    }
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
            "No delegation targets are available. The user allows them in Settings → Agents → Delegation.",
        ));
    }
    let known = || {
        targets
            .iter()
            .map(|target| target.id.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    if let Some(id) = request.target.as_deref() {
        return targets
            .iter()
            .find(|target| target.id == id)
            .ok_or_else(|| {
                format!(
                    "Unknown or not allowed target `{id}`. Allowed: {}.",
                    known()
                )
            });
    }
    if let Some(role) = request.role.as_deref() {
        return targets
            .iter()
            .find(|target| target.roles.iter().any(|known| known == role))
            .ok_or_else(|| {
                format!(
                    "No allowed target has the role `{role}`. Allowed: {}.",
                    known()
                )
            });
    }
    targets
        .first()
        .ok_or_else(|| String::from("No delegation targets are available."))
}

/// The prompt a subagent receives for `task`.
#[must_use]
pub fn subagent_prompt(task: &str) -> String {
    format!("{SUBAGENT_PREAMBLE}\n\nTask:\n{task}")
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
        let mut files: Vec<&str> = self.changed_files.iter().map(String::as_str).collect();
        let more_files = files.len().saturating_sub(MAX_CHANGED_FILES);
        files.truncate(MAX_CHANGED_FILES);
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
            "changed_files": files,
        });
        if let Some(object) = value.as_object_mut() {
            if answer_truncated {
                object.insert(String::from("answer_truncated"), json!(true));
            }
            if more_files > 0 {
                object.insert(String::from("more_changed_files"), json!(more_files));
            }
            if let Some(error) = &self.error {
                object.insert(String::from("error"), json!(error));
            }
        }
        value
    }
}

/// JSON answer of `list_delegation_targets`.
#[must_use]
pub fn targets_json(targets: &[ResolvedTarget], settings: &AgentDelegationSettings) -> Value {
    json!({
        "targets": targets
            .iter()
            .map(|target| json!({
                "id": target.id,
                "agent": target.label(),
                "provider": target.provider.as_str(),
                "profile": target.profile.as_ref().map(|profile| profile.label.clone()),
                "model": target.model,
                "roles": target.roles,
            }))
            .collect::<Vec<_>>(),
        "max_parallel": settings.max_parallel,
        "timeout_minutes": settings.timeout_minutes,
    })
}

/// Tool descriptors of the delegation tools for `tools/list`.
#[must_use]
pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": TOOL_LIST_DELEGATION_TARGETS,
            "description": "List the agents (provider, profile, model, role tags) this chat may delegate subtasks to, with the parallel limit and time limit.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false,
            },
            "annotations": {
                "readOnlyHint": true,
                "idempotentHint": true,
                "openWorldHint": false,
            },
        }),
        json!({
            "name": TOOL_DELEGATE_TASK,
            "description": "Run one focused, self-contained subtask on another allowed agent in the same project folder and wait for its result: status, final answer, changed files, and error details. The subagent has the same permissions as this chat and cannot delegate further.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "task": {
                        "type": "string",
                        "description": "Complete instructions for the subagent; it does not see this conversation.",
                    },
                    "title": {
                        "type": "string",
                        "description": "Short title shown to the user (at most 80 characters).",
                    },
                    "target": {
                        "type": "string",
                        "description": "Target id from list_delegation_targets.",
                    },
                    "role": {
                        "type": "string",
                        "description": "Role tag such as `fast` or `review`; used when no target is given.",
                    },
                },
                "required": ["task"],
                "additionalProperties": false,
            },
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": false,
                "openWorldHint": false,
            },
        }),
    ]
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
