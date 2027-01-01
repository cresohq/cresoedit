//! Remote Companion pairing card: idle prompt, active one-time QR code, and its actions.

use creso_chats_client::protocol::PhonePairing;
use creso_kit::component::{
    ActiveTheme, Sizable,
    button::{Button, ButtonVariants},
};
use creso_kit::{ClipboardItem, Context, Div, ParentElement, Styled, div, px};
use creso_remote::{QrMatrix, RemoteServerStatus};

use super::qr::render_qr_matrix;
use crate::remote_bridge::RemoteService;
use crate::workspace::CresoWorkspace;

pub(super) fn render_remote_pairing_card(
    status: &RemoteServerStatus,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    if matches!(status, RemoteServerStatus::Standby) {
        return div()
            .px_2p5()
            .py_2()
            .rounded_md()
            .bg(theme.sidebar)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(tr!("settings.pairing.pair_new_devices_in_the_cresoedit"));
    }
    if !matches!(status, RemoteServerStatus::Running { .. }) {
        return div()
            .px_2p5()
            .py_2()
            .rounded_md()
            .bg(theme.sidebar)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(tr!("settings.pairing.enable_remote_companion_above_to"));
    }

    let Some((pairing, pairing_url, qr)) = RemoteService::active_pairing_display(cx) else {
        return render_idle_pairing_prompt(cx);
    };

    render_active_pairing_qr(&pairing, pairing_url, &qr, cx)
}

fn render_idle_pairing_prompt(cx: &Context<'_, CresoWorkspace>) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .px_3()
        .py_2p5()
        .rounded_md()
        .bg(theme.sidebar)
        .border_1()
        .border_color(theme.primary)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.foreground)
                        .child(tr!("settings.pairing.pair_a_device")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr!("settings.pairing.generates_a_one_time_qr_code")),
                ),
        )
        .child(
            Button::new("settings-remote-start-pair")
                .primary()
                .small()
                .label(tr!("settings.pairing.pair_device"))
                .on_click(cx.listener(|_, _, _, cx| {
                    RemoteService::start_pairing(cx.weak_entity(), cx);
                })),
        )
}

fn render_active_pairing_qr(
    pairing: &PhonePairing,
    pairing_url: String,
    qr: &QrMatrix,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let remaining = pairing.remaining_secs();
    let code_copy = pairing.code.clone();
    let url_copy = pairing_url.clone();
    let invitation = pairing.invitation.clone();

    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_3()
        .px_2p5()
        .py_2p5()
        .rounded_md()
        .bg(theme.sidebar)
        .child(render_qr_matrix(qr))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .gap_1p5()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.foreground)
                        .child(tr!("settings.pairing.scan_with_your_phone_camera")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr!(
                            "settings.pairing.one_time_code_expires_in_s",
                            pairing = pairing.code,
                            remaining
                        )),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(pairing_url),
                )
                .children(invitation.as_ref().map(|_| {
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr!("settings.smart.invitation_explained"))
                }))
                .child(render_pairing_action_buttons(
                    invitation, url_copy, code_copy, cx,
                )),
        )
}

fn render_pairing_action_buttons(
    invitation: Option<String>,
    url_copy: String,
    code_copy: String,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap_1p5()
        .pt_1()
        .children(invitation.map(|invitation| {
            Button::new("settings-remote-copy-invitation")
                .small()
                .label(tr!("settings.smart.copy_invitation"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(invitation.clone()));
                    this.set_info(tr!("settings.smart.copied_invitation"));
                    cx.notify();
                }))
        }))
        .child(
            Button::new("settings-remote-copy-pair-url")
                .small()
                .label(tr!("settings.pairing.copy_link"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(url_copy.clone()));
                    this.set_info(tr!("settings.pairing.copied_pairing_link"));
                    cx.notify();
                })),
        )
        .child(
            Button::new("settings-remote-copy-pair-code")
                .small()
                .label(tr!("settings.pairing.copy_code"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(code_copy.clone()));
                    this.set_info(tr!("settings.pairing.copied_pairing_code"));
                    cx.notify();
                })),
        )
        .child(
            Button::new("settings-remote-cancel-pair")
                .small()
                .label(tr!("common.cancel"))
                .on_click(cx.listener(|_, _, _, cx| {
                    RemoteService::cancel_pairing(cx);
                })),
        )
}
