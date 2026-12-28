//! Remote Companion server status banner (stopped, running with URL, standing by while another
//! CresoEdit serves the port, or failed with retry).

use creso_kit::component::{ActiveTheme, Sizable, button::Button};
use creso_kit::{ClipboardItem, Context, Div, ParentElement, Styled, div, px, rgb};
use creso_remote::RemoteServerStatus;

use crate::remote_bridge::RemoteService;
use crate::workspace::CresoWorkspace;

pub(super) fn render_remote_status_banner(
    status: &RemoteServerStatus,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    match status {
        RemoteServerStatus::Stopped => div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(theme.sidebar)
            .child(
                div()
                    .w(px(8.0))
                    .h(px(8.0))
                    .rounded_full()
                    .bg(theme.muted_foreground),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!("settings.status.server_stopped_no_open_ports_or")),
            ),
        RemoteServerStatus::Standby => div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(theme.sidebar)
            .child(
                div()
                    .w(px(8.0))
                    .h(px(8.0))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(rgb(0x0022_c55e)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.foreground)
                    .child(tr!("settings.status.served_by_another_cresoedit_window")),
            ),
        RemoteServerStatus::Running {
            bound_addr,
            access_url,
            connected_clients,
        } => render_running_status_banner(bound_addr, access_url, *connected_clients, cx),
        RemoteServerStatus::Failed(err) => div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(theme.sidebar)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .min_w(px(0.0))
                    .child(
                        div()
                            .w(px(8.0))
                            .h(px(8.0))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(rgb(0x00ef_4444)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(0x00ef_4444))
                            .child(tr!("settings.status.failed_to_start", err)),
                    ),
            )
            .child(
                Button::new("settings-remote-retry")
                    .small()
                    .label(tr!("common.retry"))
                    .on_click(cx.listener(|_, _, _, cx| {
                        RemoteService::restart(cx);
                    })),
            ),
    }
}

fn render_running_status_banner(
    bound_addr: &str,
    access_url: &str,
    connected_clients: usize,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let url_copy = access_url.to_owned();
    let clients_label = tr_n!("settings.status.connected_2", connected_clients);
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2p5()
        .py_1p5()
        .rounded_md()
        .bg(theme.sidebar)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .min_w(px(0.0))
                .child(
                    div()
                        .w(px(8.0))
                        .h(px(8.0))
                        .rounded_full()
                        .bg(rgb(0x0022_c55e)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w(px(0.0))
                        .child(div().text_xs().text_color(theme.foreground).child(tr!(
                            "settings.status.running_on",
                            bound_addr,
                            clients_label
                        )))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!("URL: {access_url}")),
                        ),
                ),
        )
        .child(
            Button::new("settings-remote-copy-url")
                .small()
                .label(tr!("settings.status.copy_url"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(url_copy.clone()));
                    this.set_info(tr!("settings.status.copied_remote_url_to_clipboard"));
                    cx.notify();
                })),
        )
}
