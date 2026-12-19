//! Remote Companion pairing card: idle prompt, active one-time QR code, and its actions.

use creso_remote::{QrMatrix, RemoteServerStatus};
use gpui_kit::component::{
    ActiveTheme, Sizable,
    button::{Button, ButtonVariants},
};
use gpui_kit::{ClipboardItem, Context, Div, ParentElement, Styled, div, px};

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
            .child("Pair new devices in the CresoEdit window that serves the Remote Companion.");
    }
    if !matches!(status, RemoteServerStatus::Running { .. }) {
        return div()
            .px_2p5()
            .py_2()
            .rounded_md()
            .bg(theme.sidebar)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child("Enable Remote Companion above to generate a pairing QR code.");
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
                        .child("Pair a Phone or Mobile Browser"),
                )
                .child(
                    div().text_xs().text_color(theme.muted_foreground).child(
                        "Generates a one-time QR code & 12-character code (valid 2 minutes).",
                    ),
                ),
        )
        .child(
            Button::new("settings-remote-start-pair")
                .primary()
                .small()
                .label("Pair Device")
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Err(err) = RemoteService::start_pairing(cx) {
                        this.set_error(err);
                    }
                    cx.notify();
                })),
        )
}

fn render_active_pairing_qr(
    pairing: &creso_remote::ActivePairing,
    pairing_url: String,
    qr: &QrMatrix,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let remaining = pairing.remaining_secs();
    let code_copy = pairing.code.clone();
    let url_copy = pairing_url.clone();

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
                        .child("Scan with your phone camera"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "One-time code: {}  (expires in {remaining}s)",
                            pairing.code
                        )),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(pairing_url),
                )
                .child(render_pairing_action_buttons(url_copy, code_copy, cx)),
        )
}

fn render_pairing_action_buttons(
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
        .child(
            Button::new("settings-remote-copy-pair-url")
                .small()
                .label("Copy Link")
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(url_copy.clone()));
                    this.set_info("Copied pairing link.");
                    cx.notify();
                })),
        )
        .child(
            Button::new("settings-remote-copy-pair-code")
                .small()
                .label("Copy Code")
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(code_copy.clone()));
                    this.set_info("Copied pairing code.");
                    cx.notify();
                })),
        )
        .child(
            Button::new("settings-remote-cancel-pair")
                .small()
                .label("Cancel")
                .on_click(cx.listener(|_, _, _, cx| {
                    RemoteService::cancel_pairing(cx);
                })),
        )
}
