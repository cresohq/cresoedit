//! Delegation tools of the `cresoedit` MCP server: an agent hands a focused subtask to a subagent
//! on another allowed harness, provider, or profile.
//!
//! Resolve only allowed accounts, validate requests and format results. The host schedules
//! readiness probes on the background executor and owns the subagent sessions.

use super::model::truncate_utf8;
use creso_core::agent_delegation::AgentDelegationSettings;
use creso_core::thinking::ThinkingLevel;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::thinking::resolve_thinking;
use crate::{AccountProfile, AgentProfilesConfig, ConfigOption, ProviderId};

mod guidance;
mod limits;
mod readiness;
mod select;
mod tools;

pub(crate) use guidance::prompt_with_context;
pub use guidance::{
    DelegationNote, delegation_guidance, delegation_reminder, prompt_with_note, strip_note,
    system_prompt_channel,
};
pub use limits::{AccountLimits, LimitAccount, LimitEnd, UNKNOWN_RESET_SECS, limit_problem};
pub use readiness::{start_error, targets_json};
pub use select::{SelectError, Selection, SelectionContext, select_target, skip_message};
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
    "Use `delegate_task` for subagents instead of your own subagent or agent tool. ",
    "Use `list_delegation_targets` to check availability, then `delegate_task` with ",
    "a self-contained task and a role (CresoEdit picks a ready agent, for `review` preferably ",
    "from another provider) or a target id. Delegate independent parallel work in ",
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
    /// Reasoning effort to start with; `None` keeps the provider's default.
    pub effort: Option<ThinkingLevel>,
}

impl ResolvedTarget {
    /// `Codex · Work · gpt-5 · effort high`: which agent runs, as shown on the subagent block.
    #[must_use]
    pub fn label(&self) -> String {
        let mut parts = vec![self.provider.display_name().to_owned()];
        if let Some(profile) = &self.profile {
            parts.push(profile.label.clone());
        }
        if let Some(model) = &self.model {
            parts.push(model.clone());
        }
        if let Some(effort) = &self.effort {
            parts.push(format!("effort {}", effort.value));
        }
        parts.join(" · ")
    }
}

/// Builds the id of a target from its provider, profile id, model, and configured effort.
#[must_use]
pub fn target_id(
    provider: ProviderId,
    profile: Option<&str>,
    model: Option<&str>,
    effort: Option<&ThinkingLevel>,
) -> String {
    let mut id = provider.as_str().to_owned();
    if let Some(profile) = profile {
        id.push(':');
        id.push_str(profile);
    }
    if let Some(model) = model {
        id.push('@');
        id.push_str(model);
    }
    if let Some(effort) = effort {
        id.push('#');
        id.push_str(&effort.option);
        id.push('=');
        id.push_str(&effort.value);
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
        let id = target_id(
            provider,
            target.profile.as_deref(),
            target.model.as_deref(),
            target.effort.as_ref(),
        );
        if resolved.iter().any(|known| known.id == id) {
            continue;
        }
        resolved.push(ResolvedTarget {
            id,
            provider,
            profile,
            model: target.model.clone(),
            roles: target.roles.clone(),
            effort: target.effort.clone(),
        });
    }
    resolved
}

/// Drops the effort of each target whose provider does not offer it for the model, so its run
/// uses the provider's default. Ids stay as configured.
///
/// `known` returns the thought options reported for a provider and model, empty when nothing is
/// known (the effort then stays). It is only asked about targets with an effort.
pub fn fit_efforts(
    targets: &mut [ResolvedTarget],
    known: impl Fn(ProviderId, Option<&str>) -> Vec<ConfigOption>,
) {
    for target in targets {
        if let Some(effort) = target.effort.take() {
            let known = known(target.provider, target.model.as_deref());
            target.effort = resolve_thinking(None, Some(&effort), &known);
        }
    }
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
    /// No allowed agent could run it now (for example every one is in its usage limit); the
    /// delegating agent does the task itself.
    Skipped,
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
            Self::Skipped => "skipped",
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
    /// How CresoEdit picked the agent, for example a retry after a usage limit.
    pub note: Option<String>,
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
            agent: target.label(),
            target: target.id.clone(),
            ..Self::rejected(error)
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

    /// A call no allowed agent could run now; `reason` tells the agent to do the task itself.
    #[must_use]
    pub fn skipped(reason: impl Into<String>) -> Self {
        Self {
            status: DelegationStatus::Skipped,
            ..Self::rejected(reason)
        }
    }

    /// Whether the tool call should be reported as an error. A skipped task is no error: the
    /// result tells the agent what to do instead.
    #[must_use]
    pub const fn is_error(&self) -> bool {
        !matches!(
            self.status,
            DelegationStatus::Completed | DelegationStatus::Skipped
        )
    }

    /// JSON returned to the delegating agent, with the answer and file list capped.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let answer = self.answer.as_deref().map(|answer| {
            (
                truncate_utf8(answer, MAX_ANSWER_BYTES).0.to_owned(),
                answer.len(),
            )
        });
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
                let key = if self.status == DelegationStatus::Skipped {
                    "reason"
                } else {
                    "error"
                };
                object.insert(String::from(key), json!(error));
            }
            if let Some(note) = &self.details.note {
                object.insert(String::from("note"), json!(note));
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

#[cfg(test)]
mod tests;
