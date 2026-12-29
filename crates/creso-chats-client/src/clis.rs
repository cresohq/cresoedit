//! The agent CLIs of the computer: which are installed, and what is being installed, updated, or
//! signed in to.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use creso_agents::{AgentProfilesConfig, CliStatus, ProviderId, resolve_binary};
use serde::{Deserialize, Serialize};

use crate::words::ChatText;

/// What is known about the agent CLIs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clis {
    pub cli_statuses: BTreeMap<ProviderId, CliStatus>,
    pub cli_tasks: BTreeMap<ProviderId, CliTaskProgress>,
    /// Standalone `claude` CLI found on `PATH`, used for auth status/login before the ACP adapter
    /// is installed.
    pub claude_cli_path: Option<PathBuf>,
    /// CLIs are being looked for right now.
    pub probing: bool,
    /// Providers that were looked for.
    pub probed: BTreeSet<ProviderId>,
}

impl Clis {
    /// Whether the UI shows the "detecting" state: a probe runs or none has finished yet.
    #[must_use]
    pub fn detecting(&self) -> bool {
        self.probing || self.probed.is_empty()
    }

    /// Whether `provider`'s status is not known yet, so the UI must not call it "not installed".
    #[must_use]
    pub fn is_pending(&self, provider: ProviderId) -> bool {
        !self.cli_statuses.contains_key(&provider) && !self.probed.contains(&provider)
    }

    /// Whether every enabled provider has a known status.
    #[must_use]
    pub fn enabled_known(&self, profiles: &AgentProfilesConfig) -> bool {
        profiles
            .enabled_providers()
            .all(|provider| !self.is_pending(provider))
    }

    /// Returns whether `provider` is currently detected as installed.
    #[must_use]
    pub fn is_installed(&self, provider: ProviderId) -> bool {
        self.cli_statuses
            .get(&provider)
            .is_some_and(CliStatus::is_installed)
    }

    /// The binary of `provider`'s CLI: the one that was found, or else one on the `PATH`.
    #[must_use]
    pub fn binary(&self, provider: ProviderId, profiles: &AgentProfilesConfig) -> Option<PathBuf> {
        let known = self.cli_statuses.get(&provider);
        known.and_then(|cli| cli.binary_path.clone()).or_else(|| {
            let custom = profiles.custom_binaries.get(&provider);
            resolve_binary(provider, custom.map(PathBuf::as_path))
        })
    }

    /// Returns whether at least one enabled provider CLI is installed.
    #[must_use]
    pub fn any_enabled_installed(&self, profiles: &AgentProfilesConfig) -> bool {
        profiles
            .enabled_providers()
            .any(|provider| self.is_installed(provider))
    }

    /// Selects the preferred default provider among enabled providers.
    #[must_use]
    pub fn default_chat_provider(&self, profiles: &AgentProfilesConfig) -> Option<ProviderId> {
        let preferred = profiles.default_provider;
        profiles.enabled_providers().max_by_key(|&provider| {
            (
                self.is_installed(provider),
                provider == preferred,
                std::cmp::Reverse(provider),
            )
        })
    }

    /// Enabled providers that are installed, updatable in-app, and have a newer version available.
    ///
    /// Providers disabled in Settings → Providers never prompt for updates.
    #[must_use]
    pub fn outdated_updatable_clis(&self, profiles: &AgentProfilesConfig) -> Vec<ProviderId> {
        outdated_enabled_clis(&self.cli_statuses, profiles)
    }
}

/// Enabled providers whose installed CLI can be updated in-app and reports a newer version.
fn outdated_enabled_clis(
    statuses: &BTreeMap<ProviderId, CliStatus>,
    profiles: &AgentProfilesConfig,
) -> Vec<ProviderId> {
    profiles
        .enabled_providers()
        .filter(|p| {
            statuses
                .get(p)
                .is_some_and(|status| status.can_update_in_app() && status.needs_update())
        })
        .collect()
}

/// Live progress and log lines for an in-app CLI install, update, or login task.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliTaskProgress {
    pub running: bool,
    /// What runs, or ran last.
    pub action: Option<ChatText>,
    pub logs: Vec<String>,
    pub last_result: Option<(bool, String)>,
    pub login_profile_id: Option<String>,
}

impl CliTaskProgress {
    /// The label of what runs, in the words of the reader.
    #[must_use]
    pub fn action_label(&self) -> String {
        self.action
            .as_ref()
            .map_or_else(String::new, ChatText::text)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use creso_agents::{AgentProfilesConfig, CliStatus, ProviderId};

    use super::outdated_enabled_clis;

    fn outdated(provider: ProviderId) -> CliStatus {
        CliStatus {
            provider,
            binary_path: Some(PathBuf::from("/usr/local/bin/cli")),
            version: Some("1.0.0".into()),
            latest_version: Some("2.0.0".into()),
            update_available: Some(true),
            install_method: None,
            healthy: true,
            detail: None,
        }
    }

    #[test]
    fn disabled_providers_are_not_offered_updates() {
        let statuses: BTreeMap<_, _> = [ProviderId::Codex, ProviderId::OpenCode]
            .into_iter()
            .map(|p| (p, outdated(p)))
            .collect();
        let mut profiles = AgentProfilesConfig::default();
        let mut all = outdated_enabled_clis(&statuses, &profiles);
        all.sort();
        let mut expected = vec![ProviderId::Codex, ProviderId::OpenCode];
        expected.sort();
        assert_eq!(all, expected);
        profiles.set_provider_enabled(ProviderId::OpenCode, false);
        assert_eq!(
            outdated_enabled_clis(&statuses, &profiles),
            vec![ProviderId::Codex]
        );
    }
}
