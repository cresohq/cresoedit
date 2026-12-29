//! Window-facing CLI status, install, update, and login delegates for the agent CLIs.

use creso_chats_client::copy::ChatKey;
use creso_chats_client::protocol::{Answer, Command};
use creso_ui_agents::chats;
use std::path::PathBuf;

use creso_agents::{ALL_PROVIDERS, CliStatus, ProviderId, install_preview, trust_workspace};
use creso_kit::{App, Window};

use super::account_login::AccountCodeForm;
use crate::{Chat, ChatContext};
use creso_chats_client::protocol::ChatAction;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

impl Chat {
    pub fn is_cli_installed(&self, provider: ProviderId, cx: &App) -> bool {
        let _ = self;
        chats::clis(cx).is_some_and(|cli| cli.is_installed(provider))
    }

    pub(crate) fn default_chat_provider(&self, cx: &App) -> Option<ProviderId> {
        let state = self.agent_state(cx);
        (state.place(cx).clis()?).default_chat_provider(state.chat_profiles(cx))
    }

    /// Probes all agent CLI binaries and cached account hints off the UI thread.
    pub(crate) fn refresh_cli_statuses_async(&self, cx: &mut ChatContext<'_>) {
        if self.is_away(cx) {
            return;
        }
        let folder = Some(self.active_agent_cwd());
        chats::tell(Command::RecheckClis { folder }, cx);
    }

    /// Shows what installing `provider` will run or download, and starts the install when the
    /// user agrees.
    pub fn install_agent_cli(
        &mut self,
        provider: ProviderId,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let running = chats::clis(cx)
            .and_then(|cli| cli.cli_tasks.get(&provider))
            .is_some_and(|task| task.running);
        if running {
            return;
        }
        let preview = match install_preview(provider) {
            Ok(preview) => preview,
            Err(unavailable) => {
                self.set_error(unavailable);
                cx.notify();
                return;
            }
        };
        let answer = creso_ui_shared::confirm_dialog::ConfirmDialog::new(
            "install-agent-cli",
            tr!("agents.cli.install", product_name = provider.product_name()),
        )
        .detail(preview.summary)
        .code(preview.command)
        .secondary(tr!("common.cancel"))
        .primary(tr!("common.install"))
        .open(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Some(1) {
                return;
            }
            let _ = this.update(cx, |_, cx| {
                cx.ask(Command::InstallCli { provider }, move |ws, answer, cx| {
                    if answer == Ok(Answer::Changed(true)) {
                        ws.set_info(tr!(
                            "agents.cli.installing_cli",
                            provider = provider.display_name()
                        ));
                        cx.notify();
                    }
                });
            });
        })
        .detach();
    }

    /// Runs the CLI updater for `provider` asynchronously.
    pub(crate) fn update_agent_cli(&self, provider: ProviderId, cx: &mut ChatContext<'_>) {
        let _ = self;
        cx.ask(Command::UpdateCli { provider }, move |ws, answer, cx| {
            if answer == Ok(Answer::Changed(true)) {
                ws.set_info(tr!(
                    "agents.cli.updating_cli",
                    provider = provider.display_name()
                ));
                cx.notify();
            }
        });
    }

    /// Updates installed CLIs in parallel, preferring ones with a known newer version.
    pub(crate) fn update_all_installed_clis(&mut self, cx: &mut ChatContext<'_>) {
        let outdated = self.outdated_updatable_clis(cx);
        let targets = if outdated.is_empty() {
            ALL_PROVIDERS
                .into_iter()
                .filter(|p| {
                    chats::clis(cx)
                        .and_then(|cli| cli.cli_statuses.get(p))
                        .is_some_and(CliStatus::can_update_in_app)
                })
                .collect::<Vec<_>>()
        } else {
            outdated
        };
        if targets.is_empty() {
            self.set_info(tr!("agents.cli.no_agent_cli_installations_can_be"));
            cx.notify();
            return;
        }
        for provider in targets {
            self.update_agent_cli(provider, cx);
        }
    }

    /// Enabled providers that are installed, updatable in-app, and known to have a newer version.
    pub(crate) fn outdated_updatable_clis(&self, cx: &App) -> Vec<ProviderId> {
        let _ = self;
        let (Some(cli), Some(profiles)) = (chats::clis(cx), cx.try_global::<SharedAgentProfiles>())
        else {
            return Vec::new();
        };
        cli.outdated_updatable_clis(&profiles.config)
    }

    /// Updates every outdated in-app CLI and hides the corner toast.
    pub(crate) fn update_outdated_clis_from_toast(&mut self, cx: &mut ChatContext<'_>) {
        self.chat_window_mut().cli_update_toast_dismissed = true;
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
        &self,
        provider: ProviderId,
        profile_id: Option<&str>,
        window: &Window,
        cx: &mut ChatContext<'_>,
    ) {
        let _ = self;
        let command = Command::SignIn {
            provider,
            profile_id: profile_id.map(ToOwned::to_owned),
        };
        cx.ask_in(window, command, move |this, answer, window, cx| {
            match answer {
                Ok(Answer::SignIn {
                    asks_code: Some(false),
                }) => {
                    if let Some(settings) = this.provider_settings_mut() {
                        settings.account_code_form = None;
                    }
                    this.set_info(tr!(
                        "agents.cli.opening_login_flow_in_your_browser",
                        provider = provider.display_name()
                    ));
                }
                Ok(Answer::SignIn {
                    asks_code: Some(true),
                }) => {
                    if this.provider_settings_mut().is_none() {
                        this.open_provider_settings(window, cx);
                        this.expand_provider(provider, window, cx);
                    }
                    let form = AccountCodeForm::new(provider, window, cx);
                    if let Some(settings) = this.provider_settings_mut() {
                        settings.account_code_form = Some(form);
                    }
                }
                Ok(_) => {}
                Err(err) => this.set_error(err.text()),
            }
            cx.notify();
        });
    }

    pub(super) fn resolve_provider_binary(
        &self,
        provider: ProviderId,
        cx: &App,
    ) -> Option<PathBuf> {
        chats::binary(provider, &self.agent_state(cx).profiles, cx)
    }

    /// Trusts the chat's folder for the Cursor CLI, then lets the next message reconnect.
    pub(crate) fn trust_agent_workspace(
        &mut self,
        chat_key: ChatKey,
        session_cwd: PathBuf,
        cx: &ChatContext<'_>,
    ) {
        let Some(binary) = self.resolve_provider_binary(ProviderId::Cursor, cx) else {
            self.set_error(tr!("agents.cli.the_cursor_cli_is_not_installed"));
            return;
        };
        self.set_info(tr!("agents.cli.trusting_this_folder_for_the_cursor"));
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { trust_workspace(&binary, &session_cwd) })
                .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => {
                    cx.act_or_say(chat_key, ChatAction::FolderTrusted);
                    this.set_info(tr!("agents.cli.folder_trusted_send_your_message_again"));
                    cx.notify();
                }
                Err(err) => {
                    tracing::warn!(%err, "could not trust the folder for the Cursor CLI");
                    this.set_error(tr!("agents.cli.could_not_trust_this_folder", err));
                }
            });
        })
        .detach();
    }
}
