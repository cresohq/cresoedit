//! Process-wide CLI detection, installation, update, and account login state.
//!
//! Sharing CLI statuses across the entire process ensures headless Remote Companion workspaces
//! know which providers are available and avoids redundant CLI probes across windows.
//!
//! App start probes nothing. The first agent feature that needs statuses calls
//! [`SharedCliState::ensure_detected`] (agent panel, chats, Pilot, routines, Remote Companion), and
//! Settings → Providers calls [`SharedCliState::ensure_all_detected`] to include disabled providers.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

use creso_agents::{
    ALL_PROVIDERS, AccountLogin, AccountProfile, AgentProfilesConfig, CliStatus, CliTaskEvent,
    ProviderId, detect_clis, find_standalone_claude_cli, probe_account_hint, spawn_account_login,
    spawn_install_cli, spawn_update_cli,
};
use gpui_kit::{App, BorrowAppContext, Global, Task};

use super::AgentRegistry;
use super::cli_detection::{CliDetection, DetectionScope, wanted_providers};
use super::snapshot::resolve_provider_binary_from_cache;
use crate::agent_panel::CliTaskProgress;
use crate::host::{self, AgentHost};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

/// Periodic background CLI re-probe interval so long-running sessions notice updates.
const CLI_REFRESH_INTERVAL: Duration = Duration::from_hours(4);

/// Statuses, the standalone Claude CLI (`None` when Claude was not probed), and account hints.
type RunResult = (
    Vec<CliStatus>,
    Option<Option<PathBuf>>,
    Vec<(AccountProfile, Option<String>)>,
);

/// Process-wide cache of installed agent CLIs and in-progress install/update/login tasks.
pub struct SharedCliState {
    pub cli_statuses: BTreeMap<ProviderId, CliStatus>,
    pub cli_tasks: BTreeMap<ProviderId, CliTaskProgress>,
    /// Standalone `claude` CLI found on `PATH`, used for auth status/login before the ACP adapter is installed.
    pub claude_cli_path: Option<PathBuf>,
    detection: CliDetection,
    /// Working directory for account-hint probes of the next run (the active project).
    probe_cwd: Option<PathBuf>,
    /// Callers waiting until no detection run is in progress; dropped (closing them) then.
    waiters: Vec<async_channel::Sender<()>>,
    cli_task_tx: async_channel::Sender<CliTaskEvent>,
    _pump_task: Task<()>,
    /// Periodic re-probe, started by the first detection run.
    refresh_task: Option<Task<()>>,
    /// Versions already updated to automatically, so a failed or ineffective update of the
    /// same version is not retried after every probe.
    auto_update_attempts: BTreeSet<(ProviderId, String)>,
}

impl std::fmt::Debug for SharedCliState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SharedCliState")
            .field("cli_statuses", &self.cli_statuses)
            .finish_non_exhaustive()
    }
}

impl Global for SharedCliState {}

impl SharedCliState {
    /// Initializes the global CLI state during app bootstrap without probing any CLI.
    pub fn init(cx: &mut App) {
        let (cli_task_tx, cli_task_rx) = async_channel::unbounded();

        let pump_task = cx.spawn(async move |cx| {
            while let Ok(event) = cli_task_rx.recv().await {
                cx.update(|cx| {
                    Self::apply_cli_task_event(event, cx);
                });
            }
        });

        cx.set_global(Self {
            cli_statuses: BTreeMap::new(),
            cli_tasks: BTreeMap::new(),
            claude_cli_path: None,
            detection: CliDetection::default(),
            probe_cwd: None,
            waiters: Vec::new(),
            cli_task_tx,
            _pump_task: pump_task,
            refresh_task: None,
            auto_update_attempts: BTreeSet::new(),
        });
    }

    /// Whether the UI shows the "detecting" state: a probe runs or none has finished yet.
    #[must_use]
    pub fn detecting(&self) -> bool {
        self.detection.is_detecting()
    }

    /// Whether `provider`'s status is not known yet, so the UI must not call it "not installed".
    #[must_use]
    pub fn is_pending(&self, provider: ProviderId) -> bool {
        !self.cli_statuses.contains_key(&provider) && self.detection.is_pending(provider)
    }

    /// Whether every enabled provider has a known status.
    #[must_use]
    pub fn enabled_known(&self, profiles: &AgentProfilesConfig) -> bool {
        profiles
            .enabled_providers()
            .all(|provider| !self.is_pending(provider))
    }

    /// Starts detection of the enabled providers unless it already ran or runs.
    ///
    /// Call this wherever an agent feature is used; repeated calls are cheap and share one run.
    pub fn ensure_detected(cx: &mut App) {
        Self::ensure_scope(DetectionScope::Enabled, cx);
    }

    /// Like [`Self::ensure_detected`], including disabled providers (Settings → Providers).
    pub fn ensure_all_detected(cx: &mut App) {
        Self::ensure_scope(DetectionScope::All, cx);
    }

    /// Starts detection of the enabled providers and returns a receiver that closes once no run
    /// is in progress, or `None` when every enabled provider is already known.
    pub fn wait_for_detection(cx: &mut App) -> Option<async_channel::Receiver<()>> {
        Self::ensure_detected(cx);
        let profiles = &cx.try_global::<SharedAgentProfiles>()?.config;
        let state = cx.try_global::<Self>()?;
        if state.enabled_known(profiles) || !state.detection.is_running() {
            return None;
        }
        let (tx, rx) = async_channel::bounded(1);
        cx.update_global::<Self, _>(|state, _| state.waiters.push(tx));
        Some(rx)
    }

    fn ensure_scope(scope: DetectionScope, cx: &mut App) {
        let (Some(state), Some(profiles)) = (
            cx.try_global::<Self>(),
            cx.try_global::<SharedAgentProfiles>(),
        ) else {
            return;
        };
        let wanted = wanted_providers(scope, &profiles.config);
        // Compare first: updating the global counts as a change for retained views.
        if !state.detection.needs(&wanted) {
            return;
        }
        let run = cx.update_global::<Self, _>(|state, _| state.detection.ensure(wanted));
        Self::start_run(run, cx);
    }

    /// Returns whether `provider` is currently detected as installed.
    #[must_use]
    pub fn is_installed(&self, provider: ProviderId) -> bool {
        self.cli_statuses
            .get(&provider)
            .is_some_and(CliStatus::is_installed)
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

    /// Resolves the CLI binary for `provider` using the shared cache with PATH fallback.
    #[must_use]
    pub fn resolve_binary(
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

    /// Probes every provider CLI and its account hints again (Settings → Providers "Re-check").
    pub fn recheck_all(probe_cwd: Option<PathBuf>, cx: &mut App) {
        Self::refresh(ALL_PROVIDERS, probe_cwd, cx);
    }

    /// Probes `providers` again off the UI thread, after the run in progress if there is one.
    fn refresh(
        providers: impl IntoIterator<Item = ProviderId>,
        probe_cwd: Option<PathBuf>,
        cx: &mut App,
    ) {
        if !cx.has_global::<Self>() {
            return;
        }
        let run = cx.update_global::<Self, _>(|state, _| {
            if probe_cwd.is_some() {
                state.probe_cwd = probe_cwd;
            }
            state.detection.refresh(providers)
        });
        Self::start_run(run, cx);
    }

    /// Starts the periodic re-probe once the first run has started.
    fn arm_refresh_timer(cx: &mut App) {
        if !cx.update_global::<Self, _>(|state, _| state.detection.arm_refresh_timer()) {
            return;
        }
        let task = cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(CLI_REFRESH_INTERVAL).await;
                cx.update(|cx| {
                    let (Some(state), Some(profiles)) = (
                        cx.try_global::<Self>(),
                        cx.try_global::<SharedAgentProfiles>(),
                    ) else {
                        return;
                    };
                    let wanted = wanted_providers(DetectionScope::Enabled, &profiles.config);
                    if let Some(targets) = state.detection.refresh_targets(&wanted) {
                        Self::refresh(targets, None, cx);
                    }
                });
            }
        });
        cx.update_global::<Self, _>(|state, _| state.refresh_task = Some(task));
    }

    /// Probes `providers` (statuses and account hints) on the background executor.
    fn start_run(providers: Option<BTreeSet<ProviderId>>, cx: &mut App) {
        let Some(providers) = providers else {
            return;
        };
        if !cx.has_global::<SharedAgentProfiles>() {
            return;
        }
        Self::arm_refresh_timer(cx);
        let profiles_cfg = cx.global::<SharedAgentProfiles>().config.clone();
        let custom_binaries = profiles_cfg.custom_binaries;
        let profiles: Vec<_> = profiles_cfg
            .profiles
            .into_iter()
            .filter(|profile| {
                providers.contains(&profile.provider)
                    && profile.provider.supports_isolated_profiles()
            })
            .collect();
        let probe_claude = providers.contains(&ProviderId::Claude);
        let cwd = cx
            .update_global::<Self, _>(|state, _| state.probe_cwd.take())
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        let providers: Vec<ProviderId> = providers.into_iter().collect();

        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let statuses = detect_clis(&providers, &custom_binaries);
                    let claude_cli_path = probe_claude.then(find_standalone_claude_cli);
                    let mut hints = Vec::new();
                    for profile in profiles {
                        let binary = statuses
                            .iter()
                            .find(|status| status.provider == profile.provider)
                            .and_then(|status| status.binary_path.as_deref())
                            .or_else(|| {
                                (profile.provider == ProviderId::Claude)
                                    .then(|| claude_cli_path.as_ref().and_then(Option::as_deref))
                                    .flatten()
                            });
                        let Some(bin) = binary else {
                            continue;
                        };
                        match probe_account_hint(profile.provider, bin, &profile, &cwd) {
                            Ok(hint) => hints.push((profile, hint)),
                            Err(err) => tracing::warn!(
                                %err,
                                profile = %profile.id,
                                "Could not check which account a CLI uses"
                            ),
                        }
                    }
                    (statuses, claude_cli_path, hints)
                })
                .await;

            cx.update(|cx| Self::finish_run(result, cx));
        })
        .detach();
    }

    /// Stores a finished run's results, starts the queued run, and refreshes all windows.
    fn finish_run(result: RunResult, cx: &mut App) {
        let (statuses, claude_cli_path, hints) = result;
        if !cx.has_global::<Self>() {
            return;
        }
        let next = cx.update_global::<Self, _>(|state, _| {
            if let Some(path) = claude_cli_path {
                state.claude_cli_path = path;
            }
            for status in statuses {
                state.cli_statuses.insert(status.provider, status);
            }
            let next = state.detection.finish();
            if next.is_none() {
                state.waiters.clear();
            }
            next
        });
        if !hints.is_empty() && cx.has_global::<SharedAgentProfiles>() {
            let mut updated_cfg = cx.global::<SharedAgentProfiles>().config.clone();
            let mut changed = false;
            for (profile, hint) in hints {
                if updated_cfg.profile_by_id(&profile.id) == Some(&profile) {
                    updated_cfg.update_account_hint(profile.provider, Some(&profile.id), hint);
                    changed = true;
                }
            }
            if changed {
                cx.update_global::<SharedAgentProfiles, _>(|shared, _| {
                    shared.persist(updated_cfg);
                });
            }
        }
        Self::auto_update_outdated(cx);
        Self::start_run(next, cx);
        notify_all_windows(cx);
    }

    /// Updates enabled, outdated CLIs without asking while `auto_update_agent_clis` is on.
    ///
    /// Each newer version is tried once per provider and session; the next newer version is
    /// tried again.
    fn auto_update_outdated(cx: &mut App) {
        if !host::config(cx).is_none_or(|config| config.auto_update_agent_clis) {
            return;
        }
        let Some(profiles) = cx
            .try_global::<SharedAgentProfiles>()
            .map(|shared| shared.config.clone())
        else {
            return;
        };
        let targets = cx.update_global::<Self, _>(|state, _| {
            let outdated = outdated_enabled_clis(&state.cli_statuses, &profiles);
            new_auto_update_targets(
                outdated,
                &state.cli_statuses,
                &mut state.auto_update_attempts,
            )
        });
        for provider in targets {
            Self::update_cli(provider, cx);
        }
    }

    /// Starts the official standalone CLI installer for `provider`.
    pub fn install_cli(provider: ProviderId, cx: &mut App) -> bool {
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
            entry.action_label = tr!(
                "agents.cli_cache.installing",
                provider = provider.display_name()
            );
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
    pub fn update_cli(provider: ProviderId, cx: &mut App) -> bool {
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
            entry.action_label = tr!(
                "agents.cli_cache.updating",
                provider = provider.display_name()
            );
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
    ///
    /// # Errors
    /// Returns an error if the CLI service or binary is unavailable, or sign-in fails to launch.
    pub fn trigger_account_login(
        provider: ProviderId,
        profile_id: Option<&str>,
        cx: &mut App,
    ) -> Result<Option<AccountLogin>, String> {
        if !cx.has_global::<Self>() || !cx.has_global::<SharedAgentProfiles>() {
            return Err(String::from(tr!(
                "agents.cli_cache.cli_service_unavailable"
            )));
        }
        let profiles = cx.global::<SharedAgentProfiles>().config.clone();
        let custom = profiles.custom_binaries.get(&provider).cloned();
        let Some(binary) = Self::resolve_binary(provider, &profiles, cx).or_else(|| {
            (provider == ProviderId::Claude)
                .then(|| cx.global::<Self>().claude_cli_path.clone())
                .flatten()
        }) else {
            return Err(tr!(
                "agents.shared.cli_is_not_installed_yet",
                provider = provider.display_name()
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
            entry.action_label = tr!(
                "agents.cli_cache.signing_into",
                provider = provider.display_name()
            );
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
                // Account hints and the standalone Claude CLI may have changed with the task.
                Self::refresh([provider], None, cx);
            }
        }
        notify_all_windows(cx);
    }

    fn broadcast_status_notice(success: bool, message: &str, cx: &mut App) {
        if let Some(host) = AgentHost::get(cx) {
            (host.cli_notice)(success, message, cx);
        }
    }
}

fn notify_all_windows(cx: &mut App) {
    if let Some(host) = AgentHost::get(cx) {
        (host.notify_all_windows)(cx);
    }
}

/// The `outdated` providers whose newest version was not updated to automatically before,
/// recorded in `attempts` as tried.
fn new_auto_update_targets(
    outdated: Vec<ProviderId>,
    statuses: &BTreeMap<ProviderId, CliStatus>,
    attempts: &mut BTreeSet<(ProviderId, String)>,
) -> Vec<ProviderId> {
    outdated
        .into_iter()
        .filter(|provider| {
            let latest = statuses
                .get(provider)
                .and_then(|status| status.latest_version.clone())
                .unwrap_or_default();
            attempts.insert((*provider, latest))
        })
        .collect()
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
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;

    use creso_agents::{AgentProfilesConfig, CliStatus, ProviderId};

    use super::{new_auto_update_targets, outdated_enabled_clis};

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

    #[test]
    fn each_new_version_is_updated_to_automatically_once() {
        let mut statuses: BTreeMap<_, _> = [ProviderId::Claude, ProviderId::Codex]
            .into_iter()
            .map(|p| (p, outdated(p)))
            .collect();
        let mut attempts = BTreeSet::new();
        let both = vec![ProviderId::Claude, ProviderId::Codex];
        assert_eq!(
            new_auto_update_targets(both.clone(), &statuses, &mut attempts),
            both
        );
        // Still outdated after the update (failed): not tried again for the same version.
        assert_eq!(
            new_auto_update_targets(both.clone(), &statuses, &mut attempts),
            Vec::new()
        );
        // A newer release appears: tried again.
        if let Some(status) = statuses.get_mut(&ProviderId::Claude) {
            status.latest_version = Some("3.0.0".into());
        }
        assert_eq!(
            new_auto_update_targets(both, &statuses, &mut attempts),
            vec![ProviderId::Claude]
        );
    }
}
