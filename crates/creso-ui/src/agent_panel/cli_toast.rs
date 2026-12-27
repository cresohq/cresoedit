use creso_agents::ProviderId;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, px, rems,
};

use crate::agent_registry::SharedCliState;
use crate::workspace::CresoWorkspace;
use crate::workspace::toast_card::TOAST_WIDTH_REMS;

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

impl CresoWorkspace {
    /// Hides the toast until a CLI offers a newer version or another CLI becomes outdated.
    pub(crate) fn postpone_cli_updates(&self, cx: &mut Context<'_, Self>) {
        let outdated = self.outdated_updatable_clis(cx);
        let offered = offered_versions(&outdated, cx.try_global::<SharedCliState>())
            .map(|(provider, version)| OfferedCli::new(provider, version))
            .collect();
        CliUpdateLater::dismiss(offered, cx);
        cx.notify();
    }

    /// Corner toast when installed agent CLIs have known newer versions.
    fn cli_update_toast_detail(outdated: &[ProviderId], cx: &Context<'_, Self>) -> String {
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
        cx: &Context<'_, Self>,
    ) -> Option<impl IntoElement> {
        if self.modal.cli_update_toast_dismissed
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
        let theme = cx.theme();
        let fg = theme.popover_foreground;
        let muted = theme.muted_foreground;
        let hover = theme.secondary_hover;
        let title = tr_n!("agents.cli_toast.cli_updates_available", outdated.len());
        let detail = Self::cli_update_toast_detail(&outdated, cx);

        Some(
            div()
                .id("cli-update-toast")
                .occlude()
                .w(rems(TOAST_WIDTH_REMS))
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded_lg()
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .text_color(fg)
                .shadow_lg()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .flex_1()
                                .min_w(px(0.0))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(title),
                                )
                                .child(div().text_xs().text_color(muted).child(detail)),
                        )
                        .child(
                            div()
                                .id("cli-update-toast-dismiss")
                                .px_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_xs()
                                .text_color(muted)
                                .hover(move |s| s.bg(hover).text_color(fg))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.postpone_cli_updates(cx);
                                }))
                                .child("×"),
                        ),
                )
                .child(Self::render_cli_update_toast_actions(
                    outdated.len() == 1,
                    cx,
                )),
        )
    }

    fn render_cli_update_toast_actions(single_update: bool, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let hover = theme.secondary_hover;
        div()
            .flex()
            .flex_row()
            .justify_end()
            .gap_1p5()
            .child(
                div()
                    .id("cli-update-toast-later")
                    .px_2p5()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .bg(theme.secondary)
                    .text_color(theme.secondary_foreground)
                    .hover(move |s| s.bg(hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.postpone_cli_updates(cx);
                    }))
                    .child(tr!("common.later")),
            )
            .child(
                div()
                    .id("cli-update-toast-update")
                    .px_2p5()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .bg(theme.primary)
                    .text_color(theme.primary_foreground)
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.update_outdated_clis_from_toast(cx);
                    }))
                    .child(if single_update {
                        tr!("common.update")
                    } else {
                        tr!("agents.shared.update_all")
                    }),
            )
    }
}
