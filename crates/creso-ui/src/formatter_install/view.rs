//! Rendering of the missing-formatter modal.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme, Disableable as _, Sizable};
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use super::{FormatterInstall, InstallPhase};
use crate::install_prompt::{command_box, output_box};

const CARD_WIDTH_PX: f32 = 480.0;

impl Render for FormatterInstall {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("FormatterInstall");
        let theme = cx.theme();
        let header = div()
            .px_4()
            .py_2p5()
            .border_b_1()
            .border_color(theme.border)
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child(tr!(
                "app.formatter_install.is_not_installed",
                tool = self.tool
            ));
        div()
            .id("formatter-install-card")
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

impl FormatterInstall {
    fn render_body(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let intro = tr!(
            "app.formatter_install.files_are_formatted_with_but_it",
            language = self.language,
            tool = self.tool
        );
        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .text_xs()
            .child(div().child(intro));
        let Some(spec) = self.spec else {
            return body.child(div().text_color(muted).child(tr!(
                "app.formatter_install.install_and_format_again",
                tool = self.tool
            )));
        };
        let installer = spec.installer.display_name();
        let status = match &self.phase {
            InstallPhase::Checking => tr!("app.formatter_install.looking_for", installer),
            InstallPhase::Ready => tr!(
                "app.formatter_install.install_with",
                package = spec.package,
                installer
            ),
            InstallPhase::Manual => tr!(
                "app.formatter_install.was_not_found_install_with_this",
                installer,
                package = spec.package
            ),
            InstallPhase::Installing => tr!(
                "app.formatter_install.installing_with_this_can_take_a",
                package = spec.package,
                installer
            ),
            InstallPhase::Cancelling => tr!("app.formatter_install.stopping", installer),
            InstallPhase::Failed(_) => tr!("app.formatter_install.the_install_failed").to_owned(),
            InstallPhase::Installed => {
                tr!("app.formatter_install.installed", package = spec.package)
            }
        };
        body = body
            .child(div().text_color(muted).child(status))
            .child(command_box(
                "formatter-install-copy",
                spec.command_line(),
                cx,
            ));
        if let InstallPhase::Failed(output) = &self.phase {
            body = body.child(output_box("formatter-install-output", output.clone(), cx));
        }
        if matches!(self.phase, InstallPhase::Manual | InstallPhase::Failed(_)) {
            let url = spec.docs_url;
            body = body.child(
                div().flex().child(
                    Button::new("formatter-install-docs")
                        .small()
                        .link()
                        .label(tr!(
                            "app.formatter_install.how_to_install",
                            package = spec.package
                        ))
                        .on_click(move |_, _, cx| cx.open_url(url)),
                ),
            );
        }
        body
    }

    fn render_footer(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let mut left = div().flex().items_center();
        if self.offer_dismiss {
            left = left.child(
                Checkbox::new("formatter-install-dont-show")
                    .label(tr!("app.formatter_install.dont_show_again"))
                    .checked(self.dont_show_again)
                    .on_click(cx.listener(|modal, checked: &bool, _, cx| {
                        modal.dont_show_again = *checked;
                        cx.notify();
                    })),
            );
        }
        let cancelling = self.phase == InstallPhase::Cancelling;
        let mut buttons = div().flex().gap_2().child(
            Button::new("formatter-install-cancel")
                .small()
                .ghost()
                .label(if cancelling {
                    tr!("app.formatter_install.cancelling")
                } else {
                    tr!("common.cancel")
                })
                .disabled(cancelling)
                .on_click(cx.listener(|modal, _, _, cx| modal.cancel(cx))),
        );
        // The button shows while the installer is looked for and whenever it was found.
        if self.installer.is_some() || self.phase == InstallPhase::Checking {
            let label = match self.phase {
                InstallPhase::Installing | InstallPhase::Cancelling => {
                    tr!("app.formatter_install.installing")
                }
                InstallPhase::Failed(_) => tr!("common.try_again"),
                _ => tr!("common.install"),
            };
            buttons = buttons.child(
                Button::new("formatter-install-run")
                    .small()
                    .primary()
                    .label(label)
                    .loading(self.is_installing())
                    .disabled(!matches!(
                        self.phase,
                        InstallPhase::Ready | InstallPhase::Failed(_)
                    ))
                    .on_click(cx.listener(|modal, _, _, cx| modal.install(cx))),
            );
        }
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .px_4()
            .py_2p5()
            .border_t_1()
            .border_color(theme.border)
            .child(left)
            .child(buttons)
    }
}
