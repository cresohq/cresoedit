//! Rendering of the Connect to SSH Host dialog.

use creso_ssh::askpass::PromptKind;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use super::dialog::{Phase, SshConnectDialog};
use super::target::suggestions;

/// The form's introduction.
const FORM_INTRO: creso_i18n::Key = tr_key!("remote.ssh_remote.opens_a_folder_on_the_host");

const CARD_WIDTH_PX: f32 = 500.0;

impl Render for SshConnectDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("SshConnectDialog");
        let theme = cx.theme();
        let header = div()
            .px_4()
            .py_2p5()
            .border_b_1()
            .border_color(theme.border)
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child(match &self.phase {
                Phase::HelperOffer { .. } | Phase::InstallingHelper { .. } => {
                    tr!("remote.ssh_remote.install_the_watch_helper")
                }
                _ => tr!("remote.ssh_remote.connect_to_ssh_host"),
            });
        div()
            .id("ssh-connect-card")
            .track_focus(&self.focus_handle)
            .flex()
            .flex_col()
            .w(px(CARD_WIDTH_PX))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded_xl()
            .shadow_xl()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header)
            .child(self.render_body(cx))
            .child(self.render_footer(cx))
    }
}

impl SshConnectDialog {
    fn render_body(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let body = div().flex().flex_col().gap_2().px_4().py_3().text_xs();
        match &self.phase {
            Phase::Form { error } => {
                let mut body = body
                    .child(div().text_color(muted).child(FORM_INTRO.text()))
                    .child(label(tr!("remote.ssh_remote.host")))
                    .child(Input::new(&self.host_input).small());
                if let Some(list) = self.render_suggestions(cx) {
                    body = body.child(list);
                }
                body = body
                    .child(label(tr!("remote.ssh_remote.folder")))
                    .child(Input::new(&self.folder_input).small());
                if let Some(error) = error {
                    body = body.child(div().text_color(theme.danger).child(error.clone()));
                }
                body
            }
            Phase::Connecting { host } => body
                .child(tr!("remote.ssh_remote.connecting_to", host))
                .child(
                    div()
                        .text_color(muted)
                        .child(tr!("remote.ssh_remote.host_keys_are_checked_against_your")),
                ),
            Phase::Prompt { request, .. } => {
                let body = body
                    .child(tr!("remote.ssh_remote.asks", host = request.host))
                    .child(
                        div()
                            .p_2()
                            .rounded_md()
                            .bg(theme.secondary)
                            .font_family(theme.mono_font_family.clone())
                            .whitespace_normal()
                            .child(request.prompt.clone()),
                    );
                match request.kind {
                    PromptKind::Secret => body.child(Input::new(&self.secret_input).small()).child(
                        div()
                            .text_color(muted)
                            .child(tr!("remote.ssh_remote.sent_to_ssh_only_cresoedit_does")),
                    ),
                    PromptKind::Confirm => body.child(
                        div()
                            .text_color(muted)
                            .child(tr!("remote.ssh_remote.answer_yes_only_if_the_fingerprint")),
                    ),
                }
            }
            Phase::HelperOffer { connection, .. } => {
                let host = connection.host_name();
                body.child(creso_ssh::helper::install_explanation(host))
            }
            Phase::InstallingHelper { host } => {
                body.child(tr!("remote.ssh_remote.installing_on", host))
            }
        }
    }

    /// Hosts from the SSH config that match the Host field.
    fn render_suggestions(&self, cx: &Context<'_, Self>) -> Option<Div> {
        let typed = self.host_input.read(cx).value();
        let matches = suggestions(&self.aliases, &typed);
        if matches.is_empty() {
            return None;
        }
        let mut row = div().flex().flex_row().flex_wrap().gap_1();
        for (index, alias) in matches.into_iter().enumerate() {
            let alias = alias.to_owned();
            row = row.child(
                Button::new(("ssh-host-suggestion", index))
                    .xsmall()
                    .outline()
                    .label(alias.clone())
                    .on_click(cx.listener(move |dialog, _, window, cx| {
                        dialog.pick_suggestion(&alias, window, cx);
                    })),
            );
        }
        Some(row)
    }

    fn render_footer(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let cancel = Button::new("ssh-connect-cancel")
            .small()
            .ghost()
            .label(tr!("common.cancel"))
            .on_click(cx.listener(|dialog, _, window, cx| dialog.cancel(window, cx)));
        let mut buttons = div().flex().gap_2();
        buttons = match &self.phase {
            Phase::Form { .. } => buttons.child(cancel).child(
                Button::new("ssh-connect-run")
                    .small()
                    .primary()
                    .label(tr!("remote.ssh_remote.connect"))
                    .on_click(cx.listener(|dialog, _, window, cx| dialog.connect(window, cx))),
            ),
            Phase::Connecting { .. } => buttons.child(cancel).child(
                Button::new("ssh-connect-wait")
                    .small()
                    .primary()
                    .label(tr!("remote.ssh_remote.connecting"))
                    .loading(true),
            ),
            Phase::Prompt { request, .. } => {
                let (no, yes) = match request.kind {
                    PromptKind::Confirm => {
                        (tr!("remote.ssh_remote.no"), tr!("remote.ssh_remote.yes"))
                    }
                    PromptKind::Secret => (tr!("common.cancel"), tr!("common.continue")),
                };
                buttons
                    .child(
                        Button::new("ssh-prompt-no")
                            .small()
                            .ghost()
                            .label(no)
                            .on_click(cx.listener(|dialog, _, window, cx| {
                                dialog.answer(false, window, cx);
                            })),
                    )
                    .child(
                        Button::new("ssh-prompt-yes")
                            .small()
                            .primary()
                            .label(yes)
                            .on_click(cx.listener(|dialog, _, window, cx| {
                                dialog.answer(true, window, cx);
                            })),
                    )
            }
            Phase::HelperOffer { .. } => buttons
                .child(
                    Button::new("ssh-helper-decline")
                        .small()
                        .ghost()
                        .label(tr!("remote.ssh_remote.not_now"))
                        .on_click(cx.listener(|dialog, _, _, cx| dialog.decide_helper(false, cx))),
                )
                .child(
                    Button::new("ssh-helper-install")
                        .small()
                        .primary()
                        .label(tr!("remote.ssh_remote.install_helper"))
                        .on_click(cx.listener(|dialog, _, _, cx| dialog.decide_helper(true, cx))),
                ),
            Phase::InstallingHelper { .. } => buttons.child(
                Button::new("ssh-helper-wait")
                    .small()
                    .primary()
                    .label(tr!("remote.ssh_remote.installing"))
                    .loading(true),
            ),
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .px_4()
            .py_2p5()
            .border_t_1()
            .border_color(theme.border)
            .child(buttons)
    }
}

fn label(text: &'static str) -> Div {
    div().font_weight(FontWeight::MEDIUM).child(text)
}
