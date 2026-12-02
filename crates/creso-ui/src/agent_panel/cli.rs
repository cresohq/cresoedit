//! Window-facing CLI status, install, update, and login delegates backed by [`SharedCliState`].

use std::path::PathBuf;

use creso_agents::{ALL_PROVIDERS, CliStatus, ProviderId};
use gpui_kit::{App, Context};

use crate::agent_registry::SharedCliState;
use crate::workspace::CresoWorkspace;

/// Window-local CLI UI flags (toast dismissal).
#[derive(Default)]
pub(super) struct CliUiState {
    pub(super) update_toast_dismissed: bool,
}

impl CresoWorkspace {
    pub(crate) fn is_cli_installed(&self, provider: ProviderId, cx: &App) -> bool {
        let _ = self;
        cx.try_global::<SharedCliState>()
            .is_some_and(|cli| cli.is_installed(provider))
    }

    pub(crate) fn any_enabled_cli_installed(&self, cx: &App) -> bool {
        cx.try_global::<SharedCliState>()
            .is_some_and(|cli| cli.any_enabled_installed(&self.agents.profiles))
    }

    pub(crate) fn default_chat_provider(&self, cx: &App) -> Option<ProviderId> {
        cx.try_global::<SharedCliState>()
            .and_then(|cli| cli.default_chat_provider(&self.agents.profiles))
    }

    /// Probes all agent CLI binaries and cached account hints off the UI thread.
    pub(crate) fn refresh_cli_statuses_async(&self, cx: &mut Context<'_, Self>) {
        SharedCliState::refresh_async(Some(self.active_agent_cwd()), cx);
    }

    /// Runs the official standalone CLI installer for `provider` asynchronously.
    pub(crate) fn install_agent_cli(&mut self, provider: ProviderId, cx: &mut Context<'_, Self>) {
        if SharedCliState::install_cli(provider, cx) {
            self.set_info(format!("Installing {} CLI…", provider.display_name()));
            cx.notify();
        }
    }

    /// Runs the CLI updater for `provider` asynchronously.
    pub(crate) fn update_agent_cli(&mut self, provider: ProviderId, cx: &mut Context<'_, Self>) {
        if SharedCliState::update_cli(provider, cx) {
            self.set_info(format!("Updating {} CLI…", provider.display_name()));
            cx.notify();
        }
    }

    /// Updates installed CLIs in parallel, preferring ones with a known newer version.
    pub(crate) fn update_all_installed_clis(&mut self, cx: &mut Context<'_, Self>) {
        let outdated = self.outdated_updatable_clis(cx);
        let targets = if outdated.is_empty() {
            ALL_PROVIDERS
                .into_iter()
                .filter(|p| {
                    cx.try_global::<SharedCliState>()
                        .and_then(|cli| cli.cli_statuses.get(p))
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
    pub(crate) fn outdated_updatable_clis(&self, cx: &App) -> Vec<ProviderId> {
        let _ = self;
        cx.try_global::<SharedCliState>()
            .map_or_else(Vec::new, SharedCliState::outdated_updatable_clis)
    }

    pub(crate) fn dismiss_cli_update_toast(&mut self, cx: &mut Context<'_, Self>) {
        self.agents.cli.update_toast_dismissed = true;
        cx.notify();
    }

    /// Updates every outdated in-app CLI and hides the corner toast.
    pub(crate) fn update_outdated_clis_from_toast(&mut self, cx: &mut Context<'_, Self>) {
        self.agents.cli.update_toast_dismissed = true;
        let outdated = self.outdated_updatable_clis(cx);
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
        match SharedCliState::trigger_account_login(provider, profile_id, cx) {
            Ok(true) => {
                self.set_info(format!(
                    "Opening {} login flow in your browser…",
                    provider.display_name()
                ));
            }
            Ok(false) => {}
            Err(err) => {
                self.set_error(err);
            }
        }
        cx.notify();
    }

    pub(super) fn resolve_provider_binary(
        &self,
        provider: ProviderId,
        cx: &App,
    ) -> Option<PathBuf> {
        SharedCliState::resolve_binary(provider, &self.agents.profiles, cx)
    }
}
