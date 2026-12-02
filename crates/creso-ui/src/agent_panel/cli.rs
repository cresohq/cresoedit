//! CLI detection, installation, updates, and account sign-in.

use std::path::PathBuf;

use creso_agents::{
    ALL_PROVIDERS, CliStatus, CliTaskEvent, ProviderId, detect_all_clis, probe_account_hint,
    resolve_binary, spawn_account_login, spawn_install_cli, spawn_update_cli,
};
use gpui_kit::Context;

use super::AgentPanelState;
use crate::workspace::CresoWorkspace;

/// Workspace-local status for CLI detection and the update notification.
pub(super) struct CliUiState {
    pub(super) detecting: bool,
    pub(super) update_toast_dismissed: bool,
}

impl Default for CliUiState {
    fn default() -> Self {
        Self {
            detecting: true,
            update_toast_dismissed: false,
        }
    }
}

impl AgentPanelState {
    pub(super) fn is_cli_installed(&self, provider: ProviderId) -> bool {
        self.cli_statuses
            .get(&provider)
            .is_some_and(CliStatus::is_installed)
    }

    pub(super) fn any_enabled_cli_installed(&self) -> bool {
        self.profiles
            .enabled_providers()
            .any(|provider| self.is_cli_installed(provider))
    }

    pub(super) fn default_chat_provider(&self) -> Option<ProviderId> {
        let preferred = self.profiles.default_provider;
        self.profiles.enabled_providers().max_by_key(|&provider| {
            (
                self.is_cli_installed(provider),
                provider == preferred,
                std::cmp::Reverse(provider),
            )
        })
    }
}

impl CresoWorkspace {
    /// Probes all agent CLI binaries and cached account hints off the UI thread.
    pub(crate) fn refresh_cli_statuses_async(&mut self, cx: &Context<'_, Self>) {
        self.agents.cli.detecting = true;
        let custom_binaries = self.agents.profiles.custom_binaries.clone();
        let profiles = self.agents.profiles.profiles.clone();
        let cwd = self.active_agent_cwd();

        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let statuses = detect_all_clis(&custom_binaries);
                    let mut hints = Vec::new();
                    for profile in profiles {
                        if !profile.provider.supports_isolated_profiles() {
                            continue;
                        }
                        let binary = statuses
                            .iter()
                            .find(|status| status.provider == profile.provider)
                            .and_then(|status| status.binary_path.as_deref());
                        if let Some(bin) = binary
                            && let Ok(hint) =
                                probe_account_hint(profile.provider, bin, &profile, &cwd)
                        {
                            hints.push((profile, hint));
                        }
                    }
                    (statuses, hints)
                })
                .await;

            let _ = weak.update(cx, |this, cx| {
                let (statuses, hints) = result;
                this.agents.cli.detecting = false;
                for status in statuses {
                    this.agents.cli_statuses.insert(status.provider, status);
                }
                for (profile, hint) in hints {
                    if this.agents.profiles.profile_by_id(&profile.id) == Some(&profile) {
                        this.agents.profiles.update_account_hint(
                            profile.provider,
                            Some(&profile.id),
                            hint,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Runs the official standalone CLI installer for `provider` asynchronously.
    pub(crate) fn install_agent_cli(&mut self, provider: ProviderId, cx: &mut Context<'_, Self>) {
        let entry = self.agents.cli_tasks.entry(provider).or_default();
        if entry.running {
            return;
        }
        entry.running = true;
        entry.action_label = format!("Installing {}…", provider.display_name());
        entry.logs.clear();
        entry.last_result = None;
        let custom = self.agents.profiles.custom_binaries.get(&provider).cloned();
        let tx = self.agents.cli_task_tx.clone();
        spawn_install_cli(provider, custom, tx);
        self.set_info(format!("Installing {} CLI…", provider.display_name()));
        cx.notify();
    }

    /// Runs the CLI updater for `provider` asynchronously.
    pub(crate) fn update_agent_cli(&mut self, provider: ProviderId, cx: &mut Context<'_, Self>) {
        let entry = self.agents.cli_tasks.entry(provider).or_default();
        if entry.running {
            return;
        }
        entry.running = true;
        entry.action_label = format!("Updating {}…", provider.display_name());
        entry.logs.clear();
        entry.last_result = None;
        let status = self.agents.cli_statuses.get(&provider);
        let custom = self.agents.profiles.custom_binaries.get(&provider).cloned();
        let tx = self.agents.cli_task_tx.clone();
        spawn_update_cli(provider, status, custom, tx);
        self.set_info(format!("Updating {} CLI…", provider.display_name()));
        cx.notify();
    }

    /// Updates installed CLIs in parallel, preferring ones with a known newer version.
    pub(crate) fn update_all_installed_clis(&mut self, cx: &mut Context<'_, Self>) {
        let outdated = self.outdated_updatable_clis();
        let targets = if outdated.is_empty() {
            ALL_PROVIDERS
                .into_iter()
                .filter(|p| {
                    self.agents
                        .cli_statuses
                        .get(p)
                        .is_some_and(CliStatus::can_update_in_app)
                })
                .collect::<Vec<_>>()
        } else {
            outdated
        };
        if targets.is_empty() {
            self.set_info("No agent CLI installations can be updated from CresoEdit.");
            cx.notify();
            return;
        }
        for provider in targets {
            self.update_agent_cli(provider, cx);
        }
    }

    /// Providers that are installed, updatable in-app, and known to have a newer version.
    pub(crate) fn outdated_updatable_clis(&self) -> Vec<ProviderId> {
        ALL_PROVIDERS
            .into_iter()
            .filter(|p| {
                self.agents
                    .cli_statuses
                    .get(p)
                    .is_some_and(|status| status.can_update_in_app() && status.needs_update())
            })
            .collect()
    }

    pub(crate) fn dismiss_cli_update_toast(&mut self, cx: &mut Context<'_, Self>) {
        self.agents.cli.update_toast_dismissed = true;
        cx.notify();
    }

    /// Updates every outdated in-app CLI and hides the corner toast.
    pub(crate) fn update_outdated_clis_from_toast(&mut self, cx: &mut Context<'_, Self>) {
        self.agents.cli.update_toast_dismissed = true;
        let outdated = self.outdated_updatable_clis();
        if outdated.is_empty() {
            cx.notify();
            return;
        }
        for provider in outdated {
            self.update_agent_cli(provider, cx);
        }
    }

    /// Launches the provider's official OAuth/browser sign-in or account-switch command.
    pub(crate) fn trigger_agent_account_login(
        &mut self,
        provider: ProviderId,
        profile_id: Option<&str>,
        cx: &mut Context<'_, Self>,
    ) {
        let custom = self.agents.profiles.custom_binaries.get(&provider).cloned();
        let Some(binary) = self
            .agents
            .cli_statuses
            .get(&provider)
            .and_then(|s| s.binary_path.clone())
            .or_else(|| resolve_binary(provider, custom.as_deref()))
        else {
            self.set_error(format!(
                "{} CLI is not installed yet.",
                provider.display_name()
            ));
            cx.notify();
            return;
        };

        let profile = profile_id
            .and_then(|id| self.agents.profiles.profile_by_id(id))
            .or_else(|| self.agents.profiles.active_profile(provider))
            .cloned();

        let entry = self.agents.cli_tasks.entry(provider).or_default();
        if entry.running {
            return;
        }
        let tx = self.agents.cli_task_tx.clone();
        if let Err(err) = spawn_account_login(provider, &binary, profile.as_ref(), custom, tx) {
            self.set_error(err.to_string());
            cx.notify();
            return;
        }
        entry.running = true;
        entry.action_label = format!("Signing into {}…", provider.display_name());
        entry.login_profile_id = profile.as_ref().map(|p| p.id.clone());
        entry.logs.clear();
        entry.last_result = None;
        self.set_info(format!(
            "Opening {} login flow in your browser…",
            provider.display_name()
        ));
        cx.notify();
    }

    pub(super) fn resolve_provider_binary(&self, provider: ProviderId) -> Option<PathBuf> {
        let custom = self.agents.profiles.custom_binaries.get(&provider).cloned();
        self.agents
            .cli_statuses
            .get(&provider)
            .and_then(|s| s.binary_path.clone())
            .or_else(|| resolve_binary(provider, custom.as_deref()))
    }

    pub(super) fn apply_cli_task_event(&mut self, event: CliTaskEvent, cx: &mut Context<'_, Self>) {
        match event {
            CliTaskEvent::LogLine { provider, line } => {
                let entry = self.agents.cli_tasks.entry(provider).or_default();
                if entry.logs.len() >= 40 {
                    entry.logs.remove(0);
                }
                entry.logs.push(line);
            }
            CliTaskEvent::Finished {
                provider,
                success,
                status,
                message,
            } => {
                let entry = self.agents.cli_tasks.entry(provider).or_default();
                entry.running = false;
                let login_profile_id = entry.login_profile_id.take();
                entry.last_result = Some((success, message.clone()));
                self.agents.cli_statuses.insert(provider, status);
                if success {
                    if provider == ProviderId::Codex
                        && let Some(profile_id) = login_profile_id
                    {
                        for session in &self.agents.sessions {
                            if session.state.hub_connected
                                && session.state.profile_id.as_deref() == Some(profile_id.as_str())
                            {
                                let _ = self.agents.hub.refresh_usage(session.state.local_id);
                            }
                        }
                    }
                    self.set_info(message);
                } else {
                    self.set_error(message);
                }
                self.refresh_cli_statuses_async(cx);
            }
        }
        cx.notify();
    }
}
