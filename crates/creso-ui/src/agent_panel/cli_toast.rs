use creso_agents::ProviderId;
use creso_kit::{IntoElement, StatefulInteractiveElement};

use crate::agent_panel::{Chat, ChatContext, ChatRenderContext};
use creso_ui_agents::agent_registry::SharedCliState;
use creso_ui_shared::toast_card::{action_button, close_button, toast_card};

mod later;

pub(crate) use later::CliUpdateLater;
use later::OfferedCli;

/// Provider and offered version of each CLI in `outdated`.
fn offered_versions<'a>(
    outdated: &'a [ProviderId],
    cli: Option<&'a SharedCliState>,
) -> impl Iterator<Item = (ProviderId, Option<&'a str>)> + 'a {
    outdated.iter().map(move |provider| {
        let latest = cli
            .and_then(|cli| cli.cli_statuses.get(provider))
            .and_then(|status| status.latest_version.as_deref());
        (*provider, latest)
    })
}

impl Chat {
    /// Hides the toast until a CLI offers a newer version or another CLI becomes outdated.
    pub(crate) fn postpone_cli_updates(&self, cx: &mut ChatContext<'_>) {
        let outdated = self.outdated_updatable_clis(cx);
        let offered = offered_versions(&outdated, cx.try_global::<SharedCliState>())
            .map(|(provider, version)| OfferedCli::new(provider, version))
            .collect();
        CliUpdateLater::dismiss(offered, cx);
        cx.notify();
    }

    /// Corner toast when installed agent CLIs have known newer versions.
    fn cli_update_toast_detail(outdated: &[ProviderId], cx: &ChatRenderContext<'_>) -> String {
        if let (Some(provider), 1) = (outdated.first(), outdated.len()) {
            let status = cx
                .try_global::<SharedCliState>()
                .and_then(|cli| cli.cli_statuses.get(provider));
            match (
                status.and_then(|s| s.version.as_deref()),
                status.and_then(|s| s.latest_version.as_deref()),
            ) {
                (Some(current), Some(latest)) => {
                    format!("{} {current} → {latest}", provider.display_name())
                }
                _ => tr!(
                    "agents.cli_toast.has_a_newer_release",
                    provider = provider.display_name()
                ),
            }
        } else {
            let names: Vec<&str> = outdated
                .iter()
                .map(|provider| provider.display_name())
                .collect();
            tr!(
                "agents.cli_toast.names",
                names = names.join(tr!("common.list_separator"))
            )
        }
    }

    pub(crate) fn render_cli_update_toast(
        &self,
        cx: &ChatRenderContext<'_>,
    ) -> Option<impl IntoElement> {
        if self.chat_window().cli_update_toast_dismissed
            || cx
                .try_global::<SharedCliState>()
                .is_some_and(SharedCliState::detecting)
        {
            return None;
        }
        let outdated = self.outdated_updatable_clis(cx);
        if outdated.is_empty()
            || !CliUpdateLater::shows(
                cx,
                offered_versions(&outdated, cx.try_global::<SharedCliState>()),
            )
        {
            return None;
        }
        let close =
            close_button("cli-update-toast-dismiss", cx).on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.postpone_cli_updates(cx);
            }));
        let later = action_button("cli-update-toast-later", tr!("common.later"), false, cx)
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.postpone_cli_updates(cx);
            }));
        let update_label = if outdated.len() == 1 {
            tr!("common.update")
        } else {
            tr!("agents.shared.update_all")
        };
        let update = action_button("cli-update-toast-update", update_label, true, cx).on_click(
            cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.update_outdated_clis_from_toast(cx);
            }),
        );
        Some(toast_card(
            "cli-update-toast",
            tr_n!("agents.cli_toast.cli_updates_available", outdated.len()),
            Self::cli_update_toast_detail(&outdated, cx),
            Some(close),
            vec![later, update],
            cx,
        ))
    }
}
