//! Paired Remote Companion devices: list with last activity and revocation.
//!
//! While another CresoEdit process serves the Companion, the list is read-only: that process
//! holds the device list in memory, so a revoke has to happen there.

use creso_kit::component::{ActiveTheme, Sizable, button::Button};
use creso_kit::{Context, Div, ParentElement, Styled, div, px};
use creso_remote::PairedDeviceInfo;

use crate::remote_bridge::RemoteService;
use crate::workspace::CresoWorkspace;

pub(super) fn render_remote_devices_card(
    devices: &[PairedDeviceInfo],
    served_elsewhere: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    if devices.is_empty() {
        return div()
            .px_2p5()
            .py_2()
            .rounded_md()
            .bg(theme.sidebar)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(tr!("settings.devices.no_devices_paired_yet"));
    }

    let now_secs = creso_core::clock::unix_secs();
    let mut container = div().flex().flex_col().gap_1p5();
    for device in devices {
        let id_for_btn = device.id.clone();
        let btn_id = format!("settings-remote-revoke-{}", device.id);
        let meta_line =
            format_device_activity(device.created_at_secs, device.last_seen_at_secs, now_secs);
        let added_through = device.via.as_ref().map(|via| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr!("settings.devices.added_through", via))
        });
        let mut row = div()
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
                    .flex_col()
                    .min_w(px(0.0))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.foreground)
                            .child(device.label.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(meta_line),
                    )
                    .children(added_through),
            );
        if !served_elsewhere {
            row = row.child(
                Button::new(btn_id)
                    .small()
                    .label(tr!("settings.devices.revoke"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        RemoteService::revoke_device(id_for_btn.clone(), cx);
                        this.set_info(tr!("settings.devices.revoked_remote_device"));
                        cx.notify();
                    })),
            );
        }
        container = container.child(row);
    }

    if served_elsewhere {
        return container.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr!(
                    "settings.devices.revoke_devices_in_the_cresoedit_window"
                )),
        );
    }
    if devices.len() > 1 {
        container = container.child(
            div().flex().justify_end().pt_0p5().child(
                Button::new("settings-remote-revoke-all")
                    .small()
                    .label(tr!("settings.devices.revoke_all_devices"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        RemoteService::revoke_all_devices(cx);
                        this.set_info(tr!("settings.devices.revoked_all_remote_devices"));
                        cx.notify();
                    })),
            ),
        );
    }
    container
}
pub(super) fn format_device_activity(
    created_at_secs: u64,
    last_seen_secs: u64,
    now_secs: u64,
) -> String {
    let last_active = format_relative_age(last_seen_secs, now_secs);
    let added = format_relative_age(created_at_secs, now_secs);
    tr!("settings.devices.last_active_added", last_active, added)
}

fn format_relative_age(ts_secs: u64, now_secs: u64) -> String {
    if ts_secs == 0 {
        return String::from("unknown");
    }
    let delta = now_secs.saturating_sub(ts_secs);
    if delta < 45 {
        String::from(tr!("settings.devices.just_now"))
    } else if delta < 3_600 {
        let mins = (delta / 60).max(1);
        tr!("settings.devices.m_ago", mins)
    } else if delta < 86_400 {
        let hours = delta / 3_600;
        tr!("settings.devices.h_ago", hours)
    } else {
        let days = delta / 86_400;
        tr_n!("settings.devices.days_ago", days)
    }
}
