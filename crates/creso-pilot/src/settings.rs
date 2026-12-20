//! Per-project Pilot settings.

use std::collections::BTreeMap;

use creso_agents::{ConfigOption, ProviderId};
use serde::{Deserialize, Serialize};

use crate::thinking::{PilotThinking, resolve_thinking};

/// Default label of issues the Pilot picks up.
pub const DEFAULT_PICKUP_LABEL: &str = "agent:ready";
/// Default wait before retrying when no provider is available.
pub const DEFAULT_RETRY_MINUTES: u32 = 5;
/// Most issues the Pilot works on at the same time.
pub const MAX_PARALLEL: u8 = 4;
/// Variable every run gets with its slot number (1 to [`MAX_PARALLEL`]).
pub const SLOT_ENV_VAR: &str = "CRESO_PILOT_SLOT";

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

/// What happens to the issue branch on the remote after merging into the base branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergedRemoteBranch {
    /// Delete it, so merged issue branches do not pile up on the remote.
    #[default]
    Delete,
    /// Leave it on the remote.
    Keep,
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
    /// Priority group (0 = highest). Entries of the same priority share the work; a higher
    /// number is only used while every entry with a lower number is limited or unavailable.
    /// Settings files without the field get the entry's list position (see
    /// [`PilotSettings::providers`]); elsewhere (routines, issue overrides) it defaults to 0.
    #[serde(default)]
    pub priority: u8,
}

impl PilotProvider {
    /// A provider entry with its active profile, default model, and priority 0.
    pub const fn new(provider: ProviderId) -> Self {
        Self {
            provider,
            profile_id: None,
            model: None,
            thinking: None,
            priority: 0,
        }
    }

    /// `true` when both entries run the same provider, account, model, and thinking level
    /// (the priority is ignored).
    pub fn same_entry(&self, other: &Self) -> bool {
        self.provider == other.provider
            && self.profile_id == other.profile_id
            && self.model == other.model
            && self.thinking == other.thinking
    }
}

/// A provider entry as stored; `priority` is missing in files from before priorities existed.
#[derive(Deserialize)]
struct StoredProvider {
    #[serde(flatten)]
    entry: PilotProvider,
    #[serde(default)]
    priority: Option<u8>,
}

/// Reads the provider list, giving entries without a priority their list position, so old
/// files keep their strict fallback order. The list is sorted by priority (stable), so its order
/// is the order providers are tried in, also for hand-edited files.
fn providers_with_priority<'de, D>(deserializer: D) -> Result<Vec<PilotProvider>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let stored = Vec::<StoredProvider>::deserialize(deserializer)?;
    let mut providers: Vec<PilotProvider> = stored
        .into_iter()
        .enumerate()
        .map(|(index, stored)| PilotProvider {
            priority: stored
                .priority
                .unwrap_or_else(|| u8::try_from(index).unwrap_or(u8::MAX)),
            ..stored.entry
        })
        .collect();
    providers.sort_by_key(|entry| entry.priority);
    Ok(providers)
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
        Some("Disabled in Settings → Providers")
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
    /// What happens to the issue branch on the remote after merging into the base branch.
    pub merged_remote_branch: MergedRemoteBranch,
    /// Ordered provider list. Play is disabled while it is empty. Entries without a stored
    /// priority (files from before priorities existed) get their list position.
    #[serde(deserialize_with = "providers_with_priority")]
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
    /// Issues worked on at the same time (read through [`Self::max_parallel`]).
    pub max_parallel: u8,
    /// Runs build and test one at a time through the checks gate ([`crate::gate`]), so parallel
    /// runs do not overload the computer.
    pub checks_one_at_a_time: bool,
    /// The environment template last applied to `env` (`None` = custom variables).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<AppliedTemplate>,
}

/// The template last applied to a project's environment variables.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedTemplate {
    /// Template id (built-in or user template).
    pub id: String,
    /// The exact variables written into [`PilotSettings::env`] when the template was applied.
    /// While `env` still equals this snapshot, the project follows the template's updates.
    pub applied_env: Vec<EnvVar>,
}

impl Default for PilotSettings {
    fn default() -> Self {
        Self {
            pickup_label: String::from(DEFAULT_PICKUP_LABEL),
            base_branch: None,
            finish: FinishMode::OpenPr,
            merged_remote_branch: MergedRemoteBranch::Delete,
            providers: Vec::new(),
            retry_minutes: DEFAULT_RETRY_MINUTES,
            env: Vec::new(),
            full_auto_confirmed: false,
            notifications: true,
            issue_overrides: BTreeMap::new(),
            issue_thinking: BTreeMap::new(),
            max_parallel: 1,
            checks_one_at_a_time: true,
            template: None,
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
    ///
    /// The override gets priority 0 and every list entry is moved one priority down, so the
    /// override is always tried first while the list keeps its priority groups.
    pub fn providers_for(&self, issue: u64) -> Vec<PilotProvider> {
        let mut out: Vec<PilotProvider> = Vec::new();
        let overridden = self.issue_overrides.get(&issue);
        if let Some(first) = overridden {
            out.push(PilotProvider {
                priority: 0,
                ..first.clone()
            });
        }
        let shift = u8::from(overridden.is_some());
        for entry in &self.providers {
            if !out.iter().any(|known| known.same_entry(entry)) {
                out.push(PilotProvider {
                    priority: entry.priority.saturating_add(shift),
                    ..entry.clone()
                });
            }
        }
        out
    }

    /// Issues worked on at the same time, between 1 and [`MAX_PARALLEL`].
    pub fn max_parallel(&self) -> usize {
        usize::from(self.max_parallel.clamp(1, MAX_PARALLEL))
    }

    /// Priority for a provider the user adds: 0 for the first entry, else one below the lowest
    /// priority in the list, so a new entry is a pure fallback (the user can change it to share
    /// the work with a group).
    pub fn next_priority(&self) -> u8 {
        self.providers
            .iter()
            .map(|p| p.priority)
            .max()
            .map_or(0, |max| max.saturating_add(1))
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

    /// Environment for a run in `slot` (see [`Self::run_env_for_slot`]), plus
    /// [`crate::GATE_ENV_VAR`] with `gate_script` while checks run one at a time and the user did
    /// not set the variable.
    pub fn run_env_with_gate(
        &self,
        project: &str,
        slot: u8,
        gate_script: &std::path::Path,
    ) -> Vec<(String, String)> {
        let mut out = self.run_env_for_slot(project, slot);
        if self.checks_one_at_a_time && !out.iter().any(|(key, _)| key == crate::GATE_ENV_VAR) {
            #[cfg(windows)]
            if let Ok(exe) = std::env::current_exe() {
                let exe = crate::gate::console_exe(&exe);
                out.push(("CRESO_PILOT_EXE".into(), exe.to_string_lossy().into_owned()));
            }
            out.push((
                crate::GATE_ENV_VAR.to_owned(),
                gate_script.to_string_lossy().into_owned(),
            ));
        }
        out
    }

    /// Environment for runs with `{project}` expanded, as slot 1 (see [`Self::run_env_for_slot`]).
    pub fn run_env(&self, project: &str) -> Vec<(String, String)> {
        self.run_env_for_slot(project, 1)
    }

    /// Environment for a run in `slot`: `{project}` and `{slot}` are expanded in the values,
    /// empty keys are skipped, and [`SLOT_ENV_VAR`] is added unless the user set it.
    #[expect(
        clippy::literal_string_with_formatting_args,
        reason = "`{project}` and `{slot}` are settings placeholders, not format arguments"
    )]
    pub fn run_env_for_slot(&self, project: &str, slot: u8) -> Vec<(String, String)> {
        // Git and the project picker can return verbatim Windows paths. Template
        // suffixes use forward slashes, which verbatim paths do not interpret.
        #[cfg(windows)]
        let project = dunce::simplified(std::path::Path::new(project))
            .to_str()
            .unwrap_or(project);
        let slot = slot.to_string();
        let mut out: Vec<(String, String)> = self
            .env
            .iter()
            .filter(|var| !var.key.trim().is_empty())
            .map(|var| {
                (
                    var.key.trim().to_owned(),
                    var.value
                        .replace("{project}", project)
                        .replace("{slot}", &slot),
                )
            })
            .collect();
        if !out.iter().any(|(key, _)| key == SLOT_ENV_VAR) {
            out.push((SLOT_ENV_VAR.to_owned(), slot));
        }
        out
    }
}

mod order;

#[cfg(test)]
mod tests;
