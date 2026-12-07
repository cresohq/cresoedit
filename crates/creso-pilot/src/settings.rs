//! Per-project Pilot settings.

use std::collections::BTreeMap;

use creso_agents::{ConfigOption, ProviderId};
use serde::{Deserialize, Serialize};

use crate::thinking::{PilotThinking, resolve_thinking};

/// Default label of issues the Pilot picks up.
pub const DEFAULT_PICKUP_LABEL: &str = "agent:ready";
/// Default wait before retrying when no provider is available.
pub const DEFAULT_RETRY_MINUTES: u32 = 5;

/// What the Pilot does when an issue is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishMode {
    /// The agent opens a pull request.
    #[default]
    OpenPr,
    /// The Pilot merges the branch into the base branch once the agent's checks passed.
    MergeIntoBase,
}

impl FinishMode {
    /// Settings label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::OpenPr => "Open a PR",
            Self::MergeIntoBase => "Merge into the base branch",
        }
    }
}

/// One entry of the ordered provider list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PilotProvider {
    /// Agent CLI.
    pub provider: ProviderId,
    /// Account profile (`None` = the provider's active profile).
    #[serde(default)]
    pub profile_id: Option<String>,
    /// Model (`None` = the provider's default).
    #[serde(default)]
    pub model: Option<String>,
    /// Thinking level (`None` = "Default": the workspace's preferred config).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<PilotThinking>,
}

impl PilotProvider {
    /// A provider entry with its active profile and default model.
    pub const fn new(provider: ProviderId) -> Self {
        Self {
            provider,
            profile_id: None,
            model: None,
            thinking: None,
        }
    }
}

/// An environment variable set for every run (e.g. `CARGO_TARGET_DIR`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvVar {
    /// Variable name.
    pub key: String,
    /// Value. `{project}` expands to the project folder.
    pub value: String,
}

impl EnvVar {
    /// Parses `KEY=value` lines (blank lines and `#` comments are skipped).
    pub fn parse_lines(text: &str) -> Vec<Self> {
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .filter_map(|line| {
                let (key, value) = line.split_once('=')?;
                let key = key.trim();
                (!key.is_empty()).then(|| Self {
                    key: key.to_owned(),
                    value: value.trim().to_owned(),
                })
            })
            .collect()
    }

    /// Formats variables as `KEY=value` lines.
    pub fn format_lines(vars: &[Self]) -> String {
        vars.iter()
            .map(|var| format!("{}={}", var.key, var.value))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Why a provider cannot be added to the Pilot's list, if it cannot.
pub const fn provider_block_reason(enabled: bool, installed: bool) -> Option<&'static str> {
    if !enabled {
        Some("Disabled in Settings → Agents")
    } else if !installed {
        Some("CLI not installed")
    } else {
        None
    }
}

/// Everything configurable per project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PilotSettings {
    /// Label of issues to pick up.
    pub pickup_label: String,
    /// Base branch (`None` = the repo's default branch).
    pub base_branch: Option<String>,
    /// What happens when an issue is done.
    pub finish: FinishMode,
    /// Ordered provider list. Play is disabled while it is empty.
    pub providers: Vec<PilotProvider>,
    /// Minutes between retries when no provider is available.
    pub retry_minutes: u32,
    /// Environment variables for runs.
    pub env: Vec<EnvVar>,
    /// The user confirmed the full-auto warning for this project.
    pub full_auto_confirmed: bool,
    /// Desktop notifications for the Pilot.
    pub notifications: bool,
    /// Per-issue provider overrides chosen from the queue list.
    pub issue_overrides: BTreeMap<u64, PilotProvider>,
    /// Per-issue thinking levels chosen from the queue list; win over the provider entry's level.
    pub issue_thinking: BTreeMap<u64, PilotThinking>,
}

impl Default for PilotSettings {
    fn default() -> Self {
        Self {
            pickup_label: String::from(DEFAULT_PICKUP_LABEL),
            base_branch: None,
            finish: FinishMode::OpenPr,
            providers: Vec::new(),
            retry_minutes: DEFAULT_RETRY_MINUTES,
            env: Vec::new(),
            full_auto_confirmed: false,
            notifications: true,
            issue_overrides: BTreeMap::new(),
            issue_thinking: BTreeMap::new(),
        }
    }
}

impl PilotSettings {
    /// Trimmed pickup label, falling back to the default when empty.
    pub fn pickup_label(&self) -> &str {
        let label = self.pickup_label.trim();
        if label.is_empty() {
            DEFAULT_PICKUP_LABEL
        } else {
            label
        }
    }

    /// Retry interval in seconds (at least one minute).
    pub fn retry_secs(&self) -> u64 {
        u64::from(self.retry_minutes.max(1)) * 60
    }

    /// Provider order for `issue`: its override first, then the list without duplicates.
    pub fn providers_for(&self, issue: u64) -> Vec<PilotProvider> {
        let mut out: Vec<PilotProvider> = Vec::new();
        if let Some(first) = self.issue_overrides.get(&issue) {
            out.push(first.clone());
        }
        for entry in &self.providers {
            if !out.contains(entry) {
                out.push(entry.clone());
            }
        }
        out
    }

    /// Thinking level for running `issue` with `entry`, whose CLI reported the `known` options:
    /// the issue's level, else the entry's level (`None` = the workspace's preferred config).
    pub fn thinking_for(
        &self,
        issue: u64,
        entry: &PilotProvider,
        known: &[ConfigOption],
    ) -> Option<PilotThinking> {
        resolve_thinking(
            self.issue_thinking.get(&issue),
            entry.thinking.as_ref(),
            known,
        )
    }

    /// Environment for runs with `{project}` expanded; empty keys are skipped.
    #[expect(
        clippy::literal_string_with_formatting_args,
        reason = "`{project}` is a settings placeholder, not a format argument"
    )]
    pub fn run_env(&self, project: &str) -> Vec<(String, String)> {
        self.env
            .iter()
            .filter(|var| !var.key.trim().is_empty())
            .map(|var| {
                (
                    var.key.trim().to_owned(),
                    var.value.replace("{project}", project),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
