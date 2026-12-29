//! Where the project of the window is, if not on this computer: its SSH host, or the other computer
//! that runs its agents.

use creso_kit::component::ActiveTheme;
use creso_kit::component::tooltip::Tooltip;
use creso_kit::{
    InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, div,
};

use super::StatusBarView;
use crate::workspace::away::AwayStatus;
use crate::workspace::remote_project::RemoteStatus;

impl StatusBarView {
    /// `On Laptop`, and what is wrong with the connection.
    pub(super) fn render_away_badge(
        away: &AwayStatus,
        cx: &creso_kit::Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let color = if away.trouble.is_some() {
            theme.warning
        } else {
            theme.foreground
        };
        let on = tr!("computers.window.on_computer", name = away.name);
        div()
            .id("status-other-computer")
            .flex_shrink_0()
            .whitespace_nowrap()
            .text_color(color)
            .child(match &away.trouble {
                Some(trouble) => format!("{on} · {trouble}"),
                None => on,
            })
    }

    /// `SSH: user@host`; on a danger background with "disconnected" when the connection is
    /// down, where a click reconnects.
    pub(super) fn render_remote_badge(
        &self,
        remote: &RemoteStatus,
        cx: &creso_kit::Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let hover_surface = theme.secondary_hover;
        let badge = div()
            .id("status-ssh-host")
            .flex_shrink_0()
            .whitespace_nowrap()
            .px_1p5()
            .rounded_sm();
        if remote.connected {
            let tip = SharedString::from(tr!(
                "workspace.remote_badge.remote_project_over_ssh_as_terminals",
                identity = remote.identity
            ));
            badge
                .text_color(theme.foreground)
                .hover(move |s| s.bg(hover_surface))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(tr!(
                    "workspace.remote_badge.ssh",
                    identity = remote.identity
                ))
        } else {
            badge
                .cursor_pointer()
                .bg(theme.danger)
                .text_color(theme.danger_foreground)
                .tooltip(|window, cx| {
                    Tooltip::new(tr!(
                        "workspace.remote_badge.the_ssh_connection_is_down_click"
                    ))
                    .build(window, cx)
                })
                .on_click(self.listener(|ws, _, window, cx| {
                    crate::workspace::remote_project::reconnect_remote_project(ws, window, cx);
                }))
                .child(tr!(
                    "workspace.remote_badge.ssh_disconnected",
                    host = remote.host
                ))
        }
    }
}
