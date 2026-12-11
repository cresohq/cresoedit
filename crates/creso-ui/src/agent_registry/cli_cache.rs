//! Process-wide CLI detection, installation, update, and account login state.
//!
//! Sharing CLI statuses across the entire process ensures headless Remote Companion workspaces
//! immediately know which providers are available and avoids redundant CLI probes across windows.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use creso_agents::{
    AccountLogin, AgentProfilesConfig, CliStatus, CliTaskEvent, ProviderId, detect_all_clis,
    find_standalone_claude_cli, probe_account_hint, spawn_account_login, spawn_install_cli,
    spawn_update_cli,
};
use gpui_kit::{App, BorrowAppContext, Global, Task};

use super::AgentRegistry;
use super::snapshot::resolve_provider_binary_from_cache;
use crate::agent_panel::CliTaskProgress;
use crate::app_state::{AppState, SharedAgentProfiles};

/// Periodic background CLI re-probe interval so long-running sessions notice updates.
const CLI_REFRESH_INTERVAL: Duration = Duration::from_hours(4);

/// Process-wide cache of installed agent CLIs and in-progress install/update/login tasks.
pub(crate) struct SharedCliState {
    pub(crate) cli_statuses: BTreeMap<ProviderId, CliStatus>,
    pub(crate) cli_tasks: BTreeMap<ProviderId, CliTaskProgress>,
    /// Standalone `claude` CLI found on `PATH`, used for auth status/login before the ACP adapter is installed.
    pub(crate) claude_cli_path: Option<PathBuf>,
    pub(crate) detecting: bool,
    cli_task_tx: async_channel::Sender<CliTaskEvent>,
    _pump_task: Task<()>,
    _refresh_task: Task<()>,
}

impl Global for SharedCliState {}

impl SharedCliState {
    /// Initializes the global CLI state during app bootstrap and kicks off initial detection.
    pub(crate) fn init(cx: &mut App) {
        let (cli_task_tx, cli_task_rx) = async_channel::unbounded();

        let pump_task = cx.spawn(async move |cx| {
            while let Ok(event) = cli_task_rx.recv().await {
                cx.update(|cx| {
                    Self::apply_cli_task_event(event, cx);
                });
            }
        });

        let refresh_task = cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(CLI_REFRESH_INTERVAL).await;
                cx.update(|cx| {
                    Self::refresh_async(None, cx);
                });
            }
        });

        cx.set_global(Self {
            cli_statuses: BTreeMap::new(),
            cli_tasks: BTreeMap::new(),
            claude_cli_path: None,
            detecting: true,
            cli_task_tx,
            _pump_task: pump_task,
            _refresh_task: refresh_task,
        });

        Self::refresh_async(None, cx);
    }

    /// Returns whether `provider` is currently detected as installed.
    #[must_use]
    pub(crate) fn is_installed(&self, provider: ProviderId) -> bool {
        self.cli_statuses
            .get(&provider)
            .is_some_and(CliStatus::is_installed)
    }

    /// Returns whether at least one enabled provider CLI is installed.
    #[must_use]
    pub(crate) fn any_enabled_installed(&self, profiles: &AgentProfilesConfig) -> bool {
        profiles
            .enabled_providers()
            .any(|provider| self.is_installed(provider))
    }

    /// Selects the preferred default provider among enabled providers.
    #[must_use]
    pub(crate) fn default_chat_provider(
        &self,
        profiles: &AgentProfilesConfig,
    ) -> Option<ProviderId> {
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
    /// Providers disabled in Settings → Agents never prompt for updates.
    #[must_use]
    pub(crate) fn outdated_updatable_clis(
        &self,
        profiles: &AgentProfilesConfig,
    ) -> Vec<ProviderId> {
        outdated_enabled_clis(&self.cli_statuses, profiles)
    }

    /// Resolves the CLI binary for `provider` using the shared cache with PATH fallback.
    #[must_use]
    pub(crate) fn resolve_binary(
        provider: ProviderId,
        profiles: &AgentProfilesConfig,
        cx: &App,
    ) -> Option<PathBuf> {
        let statuses = cx.try_global::<Self>().map(|state| &state.cli_statuses);
        statuses.map_or_else(
            || {
                let empty = BTreeMap::new();
                resolve_provider_binary_from_cache(provider, profiles, &empty)
            },
            |map| resolve_provider_binary_from_cache(provider, profiles, map),
        )
    }

    /// Probes all agent CLI binaries and cached account hints off the UI thread.
    pub(crate) fn refresh_async(probe_cwd: Option<PathBuf>, cx: &mut App) {
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return;
        }
        cx.update_global::<Self, _>(|state, _| {
            state.detecting = true;
        });
        let profiles_cfg = cx.global::<SharedAgentProfiles>().config.clone();
        let custom_binaries = profiles_cfg.custom_binaries;
        let profiles = profiles_cfg.profiles;
        let cwd = probe_cwd
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));

        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let statuses = detect_all_clis(&custom_binaries);
                    let claude_cli_path = find_standalone_claude_cli();
                    let mut hints = Vec::new();
                    for profile in profiles {
                        if !profile.provider.supports_isolated_profiles() {
                            continue;
                        }
                        let binary = statuses
                            .iter()
                            .find(|status| status.provider == profile.provider)
                            .and_then(|status| status.binary_path.as_deref())
                            .or_else(|| {
                                (profile.provider == ProviderId::Claude)
                                    .then_some(claude_cli_path.as_deref())
                                    .flatten()
                            });
                        if let Some(bin) = binary
                            && let Ok(hint) =
                                probe_account_hint(profile.provider, bin, &profile, &cwd)
                        {
                            hints.push((profile, hint));
                        }
                    }
                    (statuses, claude_cli_path, hints)
                })
                .await;

            cx.update(|cx| {
                let (statuses, claude_cli_path, hints) = result;
                if cx.has_global::<Self>() {
                    cx.update_global::<Self, _>(|state, _| {
                        state.detecting = false;
                        state.claude_cli_path = claude_cli_path;
                        for status in statuses {
                            state.cli_statuses.insert(status.provider, status);
                        }
                    });
                }
                if !hints.is_empty() && cx.has_global::<SharedAgentProfiles>() {
                    let mut updated_cfg = cx.global::<SharedAgentProfiles>().config.clone();
                    let mut changed = false;
                    for (profile, hint) in hints {
                        if updated_cfg.profile_by_id(&profile.id) == Some(&profile) {
                            updated_cfg.update_account_hint(
                                profile.provider,
                                Some(&profile.id),
                                hint,
                            );
                            changed = true;
                        }
                    }
                    if changed {
                        cx.update_global::<SharedAgentProfiles, _>(|shared, _| {
                            shared.persist(updated_cfg);
                        });
                    }
                }
                notify_all_windows(cx);
            });
        })
        .detach();
    }

    /// Starts the official standalone CLI installer for `provider`.
    pub(crate) fn install_cli(provider: ProviderId, cx: &mut App) -> bool {
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return false;
        }
        let custom = cx
            .global::<SharedAgentProfiles>()
            .config
            .custom_binaries
            .get(&provider)
            .cloned();
        let started = cx.update_global::<Self, _>(|state, _| {
            let entry = state.cli_tasks.entry(provider).or_default();
            if entry.running {
                return false;
            }
            entry.running = true;
            entry.action_label = format!("Installing {}…", provider.display_name());
            entry.logs.clear();
            entry.last_result = None;
            spawn_install_cli(provider, custom, state.cli_task_tx.clone());
            true
        });
        if started {
            notify_all_windows(cx);
        }
        started
    }

    /// Starts the in-app CLI updater for `provider`.
    pub(crate) fn update_cli(provider: ProviderId, cx: &mut App) -> bool {
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return false;
        }
        let custom = cx
            .global::<SharedAgentProfiles>()
            .config
            .custom_binaries
            .get(&provider)
            .cloned();
        let started = cx.update_global::<Self, _>(|state, _| {
            let status = state.cli_statuses.get(&provider).cloned();
            let entry = state.cli_tasks.entry(provider).or_default();
            if entry.running {
                return false;
            }
            entry.running = true;
            entry.action_label = format!("Updating {}…", provider.display_name());
            entry.logs.clear();
            entry.last_result = None;
            spawn_update_cli(provider, status.as_ref(), custom, state.cli_task_tx.clone());
            true
        });
        if started {
            notify_all_windows(cx);
        }
        started
    }

    /// Launches the provider's OAuth/browser sign-in flow for `profile_id`.
    pub(crate) fn trigger_account_login(
        provider: ProviderId,
        profile_id: Option<&str>,
        cx: &mut App,
    ) -> Result<Option<AccountLogin>, String> {
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return Err(String::from("CLI service unavailable."));
        }
        let profiles = cx.global::<SharedAgentProfiles>().config.clone();
        let custom = profiles.custom_binaries.get(&provider).cloned();
        let Some(binary) = Self::resolve_binary(provider, &profiles, cx).or_else(|| {
            (provider == ProviderId::Claude)
                .then(|| cx.global::<Self>().claude_cli_path.clone())
                .flatten()
        }) else {
            return Err(format!(
                "{} CLI is not installed yet.",
                provider.display_name()
            ));
        };
        let profile = profile_id
            .and_then(|id| profiles.profile_by_id(id))
            .or_else(|| profiles.active_profile(provider))
            .cloned();

        let result = cx.update_global::<Self, _>(|state, _| {
            let entry = state.cli_tasks.entry(provider).or_default();
            if entry.running {
                return Ok(None);
            }
            let tx = state.cli_task_tx.clone();
            let login = spawn_account_login(provider, &binary, profile.as_ref(), custom, tx)
                .map_err(|err| err.to_string())?;
            entry.running = true;
            entry.action_label = format!("Signing into {}…", provider.display_name());
            entry.login_profile_id = profile.as_ref().map(|p| p.id.clone());
            entry.logs.clear();
            entry.last_result = None;
            Ok(Some(login))
        });
        if matches!(result, Ok(Some(_))) {
            notify_all_windows(cx);
        }
        result
    }

    fn apply_cli_task_event(event: CliTaskEvent, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        match event {
            CliTaskEvent::LogLine { provider, line } => {
                cx.update_global::<Self, _>(|state, _| {
                    let entry = state.cli_tasks.entry(provider).or_default();
                    if entry.logs.len() >= 40 {
                        entry.logs.remove(0);
                    }
                    entry.logs.push(line);
                });
            }
            CliTaskEvent::Finished {
                provider,
                success,
                status,
                message,
            } => {
                let login_profile_id = cx.update_global::<Self, _>(|state, _| {
                    let entry = state.cli_tasks.entry(provider).or_default();
                    entry.running = false;
                    let login_profile_id = entry.login_profile_id.take();
                    entry.last_result = Some((success, message.clone()));
                    state.cli_statuses.insert(provider, status);
                    login_profile_id
                });
                if success
                    && provider.supports_quota()
                    && let Some(profile_id) = login_profile_id
                {
                    AgentRegistry::refresh_usage_for_profile(provider, &profile_id, cx);
                }
                Self::broadcast_status_notice(success, &message, cx);
                Self::refresh_async(None, cx);
            }
        }
        notify_all_windows(cx);
    }

    fn broadcast_status_notice(success: bool, message: &str, cx: &mut App) {
        if !cx.has_global::<AppState>() {
            return;
        }
        let windows: Vec<_> = cx
            .global::<AppState>()
            .windows
            .iter()
            .map(|tracked| (tracked.handle, tracked.workspace.clone()))
            .collect();
        for (handle, weak_ws) in windows {
            let msg = message.to_owned();
            let _ = handle.update(cx, |_, _, cx| {
                if let Some(ws) = weak_ws.upgrade() {
                    ws.update(cx, |this, cx| {
                        if success {
                            this.set_info(msg);
                        } else {
                            this.set_error(msg);
                        }
                        cx.notify();
                    });
                }
            });
        }
    }
}

fn notify_all_windows(cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let windows: Vec<_> = cx
        .global::<AppState>()
        .windows
        .iter()
        .map(|tracked| (tracked.handle, tracked.workspace.clone()))
        .collect();
    for (handle, weak_ws) in windows {
        let _ = handle.update(cx, |_, _, cx| {
            if let Some(ws) = weak_ws.upgrade() {
                ws.update(cx, |_, cx| cx.notify());
            }
        });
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
