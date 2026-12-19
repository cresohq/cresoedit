//! Delegation to subagents on other harnesses (`agent_delegation` in `config.toml`).
//!
//! The user allows a list of agents (provider, account profile, and optionally a model and role
//! tags such as `fast` or `review`). A chat that turned delegation on may hand a subtask to one of
//! them; nothing else can be started. Provider and profile ids are kept as text so this crate
//! stays independent of the agent crate, which resolves and checks them.

use serde::{Deserialize, Serialize};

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

/// Role tags offered in Settings; any other lowercase tag also works.
pub const SUGGESTED_ROLES: &[&str] = &["fast", "review"];

/// One agent a chat may delegate to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegationTarget {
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
}

impl DelegationTarget {
    /// A target for `provider` and `profile` with the default model and no roles.
    #[must_use]
    pub fn new(provider: &str, profile: Option<&str>) -> Self {
        Self {
            provider: provider.to_owned(),
            profile: profile.map(str::to_owned),
            model: None,
            roles: Vec::new(),
        }
    }

    /// Whether this target names the same provider, profile, and model as `other`.
    #[must_use]
    pub fn same_agent(&self, other: &Self) -> bool {
        self.provider == other.provider
            && self.profile == other.profile
            && self.model == other.model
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

    fn sanitize(&mut self) {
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
    pub const fn is_active(&self) -> bool {
        self.enabled && !self.targets.is_empty()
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
