//! Delegation to subagents on other harnesses (`agent_delegation` in `config.toml`).
//!
//! The user allows a list of agents (provider, account profile, and optionally a model, a
//! reasoning effort, and role tags such as `fast` or `review`). A chat that turned delegation on may hand a subtask to one of
//! them; nothing else can be started. Provider and profile ids are kept as text so this crate
//! stays independent of the agent crate, which resolves and checks them.

use serde::{Deserialize, Serialize};

use crate::thinking::ThinkingLevel;

/// Subagents that may run at the same time across all chats, by default.
pub const DEFAULT_MAX_PARALLEL: u32 = 2;
/// Highest number of subagents that may run at the same time.
pub const MAX_PARALLEL_LIMIT: u32 = 4;
/// Minutes one delegated subtask may run by default.
pub const DEFAULT_TIMEOUT_MINUTES: u32 = 15;
/// Values offered by the time limit stepper, in minutes.
pub const TIMEOUT_MINUTES_STEPS: &[u32] = &[2, 5, 10, 15, 20, 30, 45, 60];
/// Most allowed targets.
pub const MAX_TARGETS: usize = 32;
/// Most role tags on one target.
pub const MAX_ROLES: usize = 8;
/// Longest role tag.
const MAX_ROLE_LEN: usize = 24;
/// Longest model id.
const MAX_MODEL_LEN: usize = 128;

/// The built-in role definitions, in display order. Never copied into the config.
pub const BUILTIN_ROLES: &[(&str, &str, bool)] = &[
    (
        "fast",
        "A quick, inexpensive model for small mechanical edits and lookups",
        false,
    ),
    (
        "review",
        "A second opinion on a diff or plan, ideally from another provider",
        true,
    ),
    ("explore", "Search the codebase to answer a question", true),
    (
        "implement",
        "Make a focused, isolated code change with tests",
        false,
    ),
    (
        "docs",
        "Write or update documentation and changelog text",
        false,
    ),
];

/// A custom role, or a built-in role resolved for display or delegation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegationRole {
    /// Tag selected by the delegating agent.
    pub name: String,
    /// Short explanation shown to the user and agent.
    pub description: String,
    /// Whether this role requires a provider that can prevent edits.
    #[serde(default)]
    pub read_only: bool,
}

const fn default_enabled() -> bool {
    true
}

/// One agent a chat may delegate to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegationTarget {
    /// Turn off without forgetting the model, profile or roles.
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Provider id (`claude`, `codex`, `cursor`, …).
    pub provider: String,
    /// Account profile id; `None` means the provider's active profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Model id; `None` uses the provider's default model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Role tags an agent can pick the target by (`fast`, `review`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<String>,
    /// Reasoning effort; `None` uses the provider's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<ThinkingLevel>,
}

impl DelegationTarget {
    /// A target for `provider` and `profile` with the default model and effort and no roles.
    #[must_use]
    pub fn new(provider: &str, profile: Option<&str>) -> Self {
        Self {
            enabled: true,
            provider: provider.to_owned(),
            profile: profile.map(str::to_owned),
            model: None,
            roles: Vec::new(),
            effort: None,
        }
    }

    /// Whether this target names the same provider, profile, model, and effort as `other`.
    #[must_use]
    pub fn same_agent(&self, other: &Self) -> bool {
        self.provider == other.provider
            && self.profile == other.profile
            && self.model == other.model
            && self.effort == other.effort
    }

    /// Adds `role` when missing, removes it otherwise. Returns whether it is set afterwards.
    pub fn toggle_role(&mut self, role: &str) -> bool {
        let Some(role) = normalize_role(role) else {
            return false;
        };
        if let Some(index) = self.roles.iter().position(|known| *known == role) {
            self.roles.remove(index);
            false
        } else if self.roles.len() < MAX_ROLES {
            self.roles.push(role);
            true
        } else {
            false
        }
    }

    pub(crate) fn sanitize(&mut self) {
        self.provider = self.provider.trim().to_ascii_lowercase();
        self.profile = self
            .profile
            .take()
            .map(|profile| profile.trim().to_owned())
            .filter(|profile| !profile.is_empty());
        self.model = self
            .model
            .take()
            .map(|model| model.trim().to_owned())
            .filter(|model| !model.is_empty() && model.len() <= MAX_MODEL_LEN);
        self.effort = self.effort.take().and_then(|effort| effort.sanitized());
        let mut roles: Vec<String> = Vec::new();
        for role in self.roles.iter().filter_map(|role| normalize_role(role)) {
            if !roles.contains(&role) && roles.len() < MAX_ROLES {
                roles.push(role);
            }
        }
        self.roles = roles;
    }
}

/// Lowercase role tag of letters, digits, `-` and `_`, or `None` when nothing is left.
#[must_use]
pub fn normalize_role(raw: &str) -> Option<String> {
    let role: String = raw
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(MAX_ROLE_LEN)
        .collect();
    (!role.is_empty()).then_some(role)
}

/// Delegation preferences (`agent_delegation` in `config.toml`). Off by default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentDelegationSettings {
    /// Whether chats can turn delegation on at all.
    pub enabled: bool,
    /// Agents a chat may delegate to; nothing else is ever started.
    pub targets: Vec<DelegationTarget>,
    /// Custom roles only. Unrecognized legacy tags keep working without a definition.
    pub roles: Vec<DelegationRole>,
    /// Notify the delegating chat of background results it did not wait for.
    pub wake_on_finish: bool,
    /// Subagents that may run at the same time across all chats.
    pub max_parallel: u32,
    /// Minutes one delegated subtask may run before it is stopped.
    pub timeout_minutes: u32,
}

impl Default for AgentDelegationSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            targets: Vec::new(),
            roles: Vec::new(),
            wake_on_finish: true,
            max_parallel: DEFAULT_MAX_PARALLEL,
            timeout_minutes: DEFAULT_TIMEOUT_MINUTES,
        }
    }
}

impl AgentDelegationSettings {
    /// Whether nothing differs from the defaults (kept out of `config.toml` then).
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Whether chats can delegate: turned on with at least one allowed target.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.enabled && self.targets.iter().any(|target| target.enabled)
    }

    /// Look up a role, preserving unknown tags without inventing a description.
    #[must_use]
    pub fn role(&self, name: &str) -> DelegationRole {
        if let Some(&(_, description, read_only)) =
            BUILTIN_ROLES.iter().find(|&&(tag, _, _)| tag == name)
        {
            return DelegationRole {
                name: name.to_owned(),
                description: description.to_owned(),
                read_only,
            };
        }
        self.roles
            .iter()
            .find(|role| role.name == name)
            .cloned()
            .unwrap_or_else(|| DelegationRole {
                name: name.to_owned(),
                description: String::new(),
                read_only: false,
            })
    }

    /// Choices in display order, followed by any legacy tags this target still carries.
    pub fn target_roles<'a>(
        &'a self,
        target: &'a DelegationTarget,
    ) -> impl Iterator<Item = (&'a str, &'a str, bool)> {
        let custom = self.roles.iter().map(|role| {
            (
                role.name.as_str(),
                role.description.as_str(),
                role.read_only,
            )
        });
        let legacy = target
            .roles
            .iter()
            .filter(|name| {
                !BUILTIN_ROLES.iter().any(|&(tag, _, _)| tag == *name)
                    && !self.roles.iter().any(|role| &role.name == *name)
            })
            .map(|name| (name.as_str(), "", false));
        BUILTIN_ROLES.iter().copied().chain(custom).chain(legacy)
    }

    /// Create a custom role or edit an existing one and carry its assignments across a rename.
    ///
    /// # Errors
    ///
    /// Rejects invalid or duplicate names, built-in overrides and missing original roles.
    pub fn save_role(
        &mut self,
        original: Option<&str>,
        mut role: DelegationRole,
    ) -> Result<(), &'static str> {
        let name = role.name.trim().to_ascii_lowercase();
        if normalize_role(&name).as_deref() != Some(name.as_str()) {
            return Err(
                "Use 1–24 letters (a–z), digits, hyphens or underscores for the role name.",
            );
        }
        if BUILTIN_ROLES.iter().any(|&(tag, _, _)| tag == name)
            || self
                .roles
                .iter()
                .any(|known| known.name == name && Some(known.name.as_str()) != original)
        {
            return Err("A role with this name already exists.");
        }
        role.name.clone_from(&name);
        role.description = role
            .description
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(original) = original {
            let existing = self
                .roles
                .iter_mut()
                .find(|r| r.name == original)
                .ok_or("This role no longer exists.")?;
            *existing = role;
            if name != original {
                for target in &mut self.targets {
                    if let Some(index) = target.roles.iter().position(|tag| tag == original) {
                        target.roles.remove(index);
                        if !target.roles.contains(&name) {
                            target.roles.insert(index, name.clone());
                        }
                    }
                }
            }
        } else {
            self.roles.push(role);
        }
        Ok(())
    }

    /// Remove a custom role from the list and from every target, even disabled ones.
    pub fn remove_role(&mut self, name: &str) {
        if let Some(index) = self.roles.iter().position(|role| role.name == name) {
            self.roles.remove(index);
            for target in &mut self.targets {
                target.roles.retain(|tag| tag != name);
            }
        }
    }

    /// Time limit of one delegated subtask, in seconds.
    #[must_use]
    pub fn timeout_secs(&self) -> u64 {
        u64::from(self.timeout_minutes).saturating_mul(60)
    }

    /// Adds `target` unless the same agent is already allowed. Returns whether it was added.
    pub fn add_target(&mut self, mut target: DelegationTarget) -> bool {
        target.sanitize();
        if target.provider.is_empty()
            || self.targets.len() >= MAX_TARGETS
            || self.targets.iter().any(|known| known.same_agent(&target))
        {
            return false;
        }
        self.targets.push(target);
        true
    }

    /// Keeps values inside the ranges Settings offers and drops broken or duplicate targets.
    pub fn sanitize(&mut self) {
        self.max_parallel = self.max_parallel.clamp(1, MAX_PARALLEL_LIMIT);
        self.timeout_minutes = clamp_to_steps(self.timeout_minutes);
        for role in std::mem::take(&mut self.roles) {
            let name = role.name.clone();
            if let Err(reason) = self.save_role(None, role) {
                tracing::warn!(role = %name, reason, "Ignoring a delegation role from the settings");
            }
        }
        let mut targets: Vec<DelegationTarget> = Vec::new();
        for mut target in std::mem::take(&mut self.targets) {
            target.sanitize();
            if !target.provider.is_empty()
                && targets.len() < MAX_TARGETS
                && !targets.iter().any(|known| known.same_agent(&target))
            {
                targets.push(target);
            }
        }
        self.targets = targets;
    }

    /// The next time limit step up (`up`) or down from the current one.
    #[must_use]
    pub fn step_timeout(&self, up: bool) -> u32 {
        let current = clamp_to_steps(self.timeout_minutes);
        let index = TIMEOUT_MINUTES_STEPS
            .iter()
            .position(|step| *step == current)
            .unwrap_or_default();
        let next = if up {
            index.saturating_add(1)
        } else {
            index.saturating_sub(1)
        };
        TIMEOUT_MINUTES_STEPS
            .get(next)
            .or_else(|| TIMEOUT_MINUTES_STEPS.last())
            .copied()
            .unwrap_or(DEFAULT_TIMEOUT_MINUTES)
    }
}

/// The closest offered step at or above `minutes`, or the largest step.
fn clamp_to_steps(minutes: u32) -> u32 {
    TIMEOUT_MINUTES_STEPS
        .iter()
        .copied()
        .find(|step| *step >= minutes)
        .or_else(|| TIMEOUT_MINUTES_STEPS.last().copied())
        .unwrap_or(DEFAULT_TIMEOUT_MINUTES)
}

#[cfg(test)]
mod tests;
